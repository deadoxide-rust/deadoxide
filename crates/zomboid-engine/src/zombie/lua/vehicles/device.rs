//! zombie.radio.devices.DeviceData, with its DevicePresets and PresetEntry, as the live object of a radio or television:
//! of an item (`Parent::Item`), of one in the world (`Parent::Iso`) and of a vehicle's radio (`Parent::Part`). Its
//! batteries, presets, tapes, sounds and noise. Who hears it and where its text goes: `lua::radio_devices`.
//!
//! In single player `transmitDeviceDataState` and the packets do nothing. NOT PORTED: voice chat (`doReceiveMPSignal`),
//! `IsoPlayer.updateEquippedRadioFreq` (it tells the voice server).
#![allow(clippy::neg_cmp_op_on_partial_ord)] // the comparisons as written in Java: a NaN takes the same branch
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::part::{Item, VehiclePartObject};
use super::Cx;
use crate::fmod::fmod::fmod_sound_emitter::{
    FmodSoundEmitter, ParameterId, ParameterListId, SoundCore,
};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::audio::audio_system::EmitterId;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_float, script_int, script_str,
};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_grid_square::{line_clear, GetSquare, TestResults};
use crate::zombie::lua::container_items::{outermost_container, with_script_and_all, world_item};
use crate::zombie::lua::container_search::item_has_tag;
use crate::zombie::lua::exposed_doors::{change_at, request, room_index, WorldRequest};
use crate::zombie::lua::exposed_game_time::with_game_time;
use crate::zombie::lua::exposed_inventory_item::write_item;
use crate::zombie::lua::exposed_item_container::parent_object;
use crate::zombie::lua::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_opt, ret_str,
    string_arg, string_arg_nn, this, translator_get_text, type_error, ud, want_args,
    ArrayListObject, State,
};
use crate::zombie::lua::exposed_player::{with_tables, IsoPlayerObject, MapObjectObject};
use crate::zombie::lua::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::zombie::lua::item_place::{
    add_item, character_of, container_of, do_remove_item, hand, item_of, read_item, write_container,
};
use crate::zombie::lua::item_uses::{current_uses_float, max_uses, set_current_uses};
use crate::zombie::lua::radio_devices::{self, DeviceText};
use crate::zombie::lua::sound_host::AudioHost;
use crate::zombie::radio::devices::device_data::{DeviceData, DevicePresets};
use crate::zombie::radio::zomboid_radio::ZomboidRadio;
use crate::zombie::world_sound_manager::distance_to_squared_3d;

type Js = Rc<JavaStatics>;
type At = (i32, i32, i32);

pub const DEVICE: &str = "zombie.radio.devices.DeviceData";
pub const PRESETS: &str = "zombie.radio.devices.DevicePresets";
pub const ENTRY: &str = "zombie.radio.devices.PresetEntry";

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                super::java_name($class, self)
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn as_any_rc(self: Rc<Self>) -> Option<Rc<dyn std::any::Any>> {
                Some(self)
            }
        }
    };
}

// ---- the presets, live as Lua edits them ----

/// zombie.radio.devices.PresetEntry
pub struct EntryObject {
    name: RefCell<Option<String>>,
    frequency: Cell<i32>,
}
userdata!(EntryObject, ENTRY);

impl EntryObject {
    fn object(name: Option<String>, frequency: i32) -> Object {
        ud(Rc::new(EntryObject {
            name: RefCell::new(name),
            frequency: Cell::new(frequency),
        }))
    }
}

/// zombie.radio.devices.DevicePresets. The Lua changes `getPresets()` itself (`add`, `remove`) and its entries.
pub struct PresetsObject {
    max_presets: Cell<i32>,
    /// the `ArrayList<PresetEntry>`
    list: RefCell<Rc<dyn Userdata>>,
}
userdata!(PresetsObject, PRESETS);

impl PresetsObject {
    fn new(p: &DevicePresets) -> Rc<Self> {
        let o = Rc::new(PresetsObject {
            max_presets: Cell::new(p.max_presets),
            list: RefCell::new(Rc::new(ArrayListObject::default())),
        });
        o.fill(p);
        o
    }
    fn with_list<R>(&self, f: impl FnOnce(&mut Vec<Object>) -> R) -> Result<R, Fail> {
        let list = self.list.borrow().clone();
        let l = list.as_any().downcast_ref::<ArrayListObject>();
        let mut l = l.ok_or_else(npe)?.0.borrow_mut();
        Ok(f(&mut l))
    }
    fn fill(&self, p: &DevicePresets) {
        if self.saved() == *p {
            return;
        }
        self.max_presets.set(p.max_presets);
        let new = p.presets.iter();
        let new: Vec<_> = new
            .map(|(n, f)| EntryObject::object(Some(n.clone()), *f))
            .collect();
        let _ = self.with_list(|l| *l = new);
    }
    /// What `DevicePresets.save` writes
    fn saved(&self) -> DevicePresets {
        let presets = self.with_list(|l| {
            let entries = l.iter().filter_map(|o| match o {
                Object::Userdata(u) => {
                    let e = u.as_any().downcast_ref::<EntryObject>()?;
                    let name = e.name.borrow().clone().unwrap_or_default();
                    Some((name, e.frequency.get()))
                }
                _ => None,
            });
            entries.collect()
        });
        DevicePresets {
            max_presets: self.max_presets.get(),
            presets: presets.unwrap_or_default(),
        }
    }
    /// Runs `f` on the entry `id`; None when there is none.
    fn entry<R>(&self, id: i32, f: impl FnOnce(&EntryObject) -> R) -> Result<Option<R>, Fail> {
        let e = self.with_list(|l| usize::try_from(id).ok().and_then(|i| l.get(i).cloned()))?;
        Ok(match e {
            Some(Object::Userdata(u)) => u.as_any().downcast_ref::<EntryObject>().map(f),
            _ => None,
        })
    }
    /// zombie.radio.devices.DevicePresets.addPreset
    fn add_preset(&self, name: Option<String>, frequency: i32) -> Result<(), Fail> {
        let max = self.max_presets.get();
        self.with_list(|l| {
            let known = l.iter().any(|o| match o {
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<EntryObject>()
                    .is_some_and(|e| e.frequency.get() == frequency || *e.name.borrow() == name),
                _ => false,
            });
            if !known && (l.len() as i32) < max {
                l.push(EntryObject::object(name, frequency));
            }
        })
    }
}

fn arg<T: 'static>(cf: &FrameRef, i: i32, class: &str) -> Result<Option<Rc<T>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.clone().as_any_rc().map(|a| a.downcast::<T>()) {
            Some(Ok(o)) => Ok(Some(o)),
            _ => Err(type_error(class, &Object::Userdata(u))),
        },
        o => Err(type_error(class, &o)),
    }
}

/// `new DevicePresets()`, `new DevicePresets(other)`, `new PresetEntry()`, `new PresetEntry(name, frequency)`
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (DEVICE, "new") => |_, _, cf, n| {
            // DeviceData(), DeviceData(WaveSignalDevice): `setDeviceData` gives the parent
            if n > 1 {
                want_args(n, false, 1)?;
            }
            ret(cf, ud(DeviceObject::new(DeviceData::new(), Parent::None)))
        },
        (PRESETS, "new") => |_, _, cf, n| {
            let from = if n == 0 {
                DevicePresets {
                    max_presets: 10,
                    presets: Vec::new(),
                }
            } else {
                want_args(n, false, 1)?;
                let other = arg::<PresetsObject>(cf, 0, PRESETS)?;
                other.ok_or_else(npe)?.saved()
            };
            ret(cf, ud(PresetsObject::new(&from)))
        },
        (ENTRY, "new") => |_, _, cf, n| {
            if n == 0 {
                // the fields' initialisers
                return ret(cf, EntryObject::object(Some("New preset".into()), 93200));
            }
            want_args(n, false, 2)?;
            let e = EntryObject::object(string_arg(cf, 0)?, int_arg(cf, 1)?);
            ret(cf, e)
        },
        _ => return None,
    })
}

macro_rules! on {
    ($t:ty, $n:expr, |$v:ident, $cf:ident| $e:expr) => {{
        let f: Imp = |_, _, $cf, n| {
            want_args(n, true, $n)?;
            let u = this::<$t>($cf)?;
            let $v = u.as_any().downcast_ref::<$t>().ok_or_else(npe)?;
            $e
        };
        f
    }};
}

pub fn entry_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getName" => on!(EntryObject, 0, |e, cf| {
            let name = e.name.borrow().clone();
            ret_str(cf, name.as_deref())
        }),
        "setName" => on!(EntryObject, 1, |e, cf| {
            *e.name.borrow_mut() = string_arg(cf, 1)?;
            Ok(0)
        }),
        "getFrequency" => on!(EntryObject, 0, |e, cf| ret_int(cf, e.frequency.get())),
        "setFrequency" => on!(EntryObject, 1, |e, cf| {
            e.frequency.set(int_arg(cf, 1)?);
            Ok(0)
        }),
        _ => return None,
    })
}

/// NOT PORTED: getPresetsLua (no script calls it). shortcut: a change made here reaches the save with the next
/// `transmitPresets` or change of the device, as the game's own scripts do; a mod that never calls it loses it.
pub fn presets_method(name: &str) -> Option<Imp> {
    fn named(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
        Ok(Some(
            string_arg(cf, i)?.unwrap_or_else(|| "name-is-null".into()),
        ))
    }
    Some(match name {
        "getPresets" => on!(PresetsObject, 0, |p, cf| {
            let list = p.list.borrow().clone();
            ret(cf, Object::Userdata(list))
        }),
        "setPresets" => on!(PresetsObject, 1, |p, cf| {
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            if !u.as_any().is::<ArrayListObject>() {
                return Err(type_error("ArrayList", &Object::Userdata(u)));
            }
            *p.list.borrow_mut() = u;
            Ok(0)
        }),
        "getMaxPresets" => on!(PresetsObject, 0, |p, cf| ret_int(cf, p.max_presets.get())),
        "setMaxPresets" => on!(PresetsObject, 1, |p, cf| {
            p.max_presets.set(int_arg(cf, 1)?);
            Ok(0)
        }),
        "addPreset" => on!(PresetsObject, 2, |p, cf| {
            p.add_preset(string_arg(cf, 1)?, int_arg(cf, 2)?)?;
            Ok(0)
        }),
        "removePreset" => on!(PresetsObject, 1, |p, cf| {
            let id = int_arg(cf, 1)?;
            p.with_list(|l| {
                if id >= 0 && (id as usize) < l.len() {
                    l.remove(id as usize);
                }
            })?;
            Ok(0)
        }),
        "getPresetName" => on!(PresetsObject, 1, |p, cf| {
            let name = p.entry(int_arg(cf, 1)?, |e| e.name.borrow().clone())?;
            match name {
                Some(name) => ret_str(cf, name.as_deref()),
                None => ret_str(cf, Some("")),
            }
        }),
        "getPresetFreq" => on!(PresetsObject, 1, |p, cf| {
            let f = p.entry(int_arg(cf, 1)?, |e| e.frequency.get())?;
            ret_int(cf, f.unwrap_or(-1))
        }),
        "setPresetName" => on!(PresetsObject, 2, |p, cf| {
            let name = named(cf, 2)?;
            p.entry(int_arg(cf, 1)?, |e| *e.name.borrow_mut() = name)?;
            Ok(0)
        }),
        "setPresetFreq" => on!(PresetsObject, 2, |p, cf| {
            let f = int_arg(cf, 2)?;
            p.entry(int_arg(cf, 1)?, |e| e.frequency.set(f))?;
            Ok(0)
        }),
        "setPreset" => on!(PresetsObject, 3, |p, cf| {
            let (name, f) = (named(cf, 2)?, int_arg(cf, 3)?);
            p.entry(int_arg(cf, 1)?, |e| {
                *e.name.borrow_mut() = name;
                e.frequency.set(f);
            })?;
            Ok(0)
        }),
        "clearPresets" => on!(PresetsObject, 0, |p, _cf| {
            p.with_list(Vec::clear)?;
            Ok(0)
        }),
        _ => return None,
    })
}

// ---- the device ----

/// `DeviceData.parent`
#[derive(Clone)]
pub enum Parent {
    None,
    /// zombie.vehicles.VehiclePart
    Part(Weak<VehiclePartObject>),
    /// zombie.inventory.types.Radio
    Item(Item),
    /// zombie.iso.objects.IsoWaveSignal
    Iso(Weak<MapObjectObject>),
}

/// A DeviceData as a Lua value. `data` holds what is saved; the rest is lost with the session, as in the original.
pub struct DeviceObject {
    pub data: RefCell<DeviceData>,
    pub parent: RefCell<Parent>,
    /// `presets` once Lua asked for them: from then on they are here, and `data` follows (`pull`)
    presets: RefCell<Option<Rc<PresetsObject>>>,
    last_minute_stamp: Cell<i64>,
    listen_cnt: Cell<i32>,
    last_recorded_distance: Cell<i32>,
    signal_counter: Cell<f32>,
    sound_counter: Cell<f32>,
    next_static_sound: Cell<f32>,
    do_trigger_world_sound: Cell<bool>,
    /// `playingMedia`: its index in RecordedMedia
    playing_media: Cell<Option<usize>>,
    is_playing_media: Cell<bool>,
    media_line_index: Cell<i32>,
    line_counter: Cell<f32>,
    is_stopping_media: Cell<bool>,
    stop_media_counter: Cell<f32>,
    emitter: Cell<Option<EmitterId>>,
    /// `parameterList` with its ParameterDeviceVolume, made with the first emitter
    parameters: Cell<Option<(ParameterListId, ParameterId)>>,
    radio_loop_sound: Cell<i64>,
}
userdata!(DeviceObject, DEVICE);

/// What the devices ask of the game's clock in one update.
#[derive(Clone, Copy)]
pub struct Tick {
    /// GameTime.getMinutesStamp
    pub now: i64,
    /// GameTime.getMultiplier
    pub multiplier: f32,
}

impl Tick {
    pub fn new(cx: &Cx) -> Tick {
        let mut now = 0;
        with_game_time(cx.s, |g| now = g.minutes_stamp);
        Tick {
            now,
            multiplier: cx.multiplier(),
        }
    }
}

/// The IsoObject a device sounds from (`getIsoObject`): its position and Lua value
struct Source {
    at: [f32; 3],
    character: bool,
    object: Object,
}

impl Source {
    fn player(p: &Rc<IsoPlayerObject>) -> Source {
        let at = {
            let player = p.player.borrow();
            let m = &player.character.moving;
            [m.x, m.y, m.z]
        };
        Source {
            at,
            character: true,
            object: ud(p.clone()),
        }
    }
    fn object(o: Rc<MapObjectObject>) -> Source {
        Source {
            at: [o.at.0 as f32, o.at.1 as f32, o.at.2 as f32],
            character: false,
            object: ud(o),
        }
    }
}

/// The order java.util.HashMap<Integer, V> walks its entries in: by bucket (the entries of one bucket by key here,
/// by insertion there).
fn java_order(map: &HashMap<i32, String>) -> Vec<(i32, String)> {
    let mut all: Vec<_> = map.iter().map(|(k, v)| (*k, v.clone())).collect();
    all.sort_by_key(|(k, _)| (java_bucket(*k, map.len()), *k));
    all
}

/// The bucket of an Integer key in a java.util.HashMap that grew to `len` entries
pub fn java_bucket(key: i32, len: usize) -> u32 {
    let mut buckets = 16u32;
    while len as u32 > buckets / 4 * 3 {
        buckets *= 2;
    }
    let h = key as u32;
    (h ^ (h >> 16)) & (buckets - 1)
}

fn channels(cx: &Cx, category: &str) -> Vec<(i32, String)> {
    let r = cx.s.state.radio.borrow();
    r.radio
        .names
        .get_channel_list(category)
        .map_or_else(Vec::new, java_order)
}

/// zombie.radio.devices.DevicePresets.addPreset
fn add_preset(d: &mut DeviceData, name: String, frequency: i32) {
    if let Some(p) = d.presets.as_mut() {
        if p.presets.iter().any(|(n, f)| *f == frequency || *n == name) {
            return;
        }
        if (p.presets.len() as i32) < p.max_presets {
            p.presets.push((name, frequency));
        }
    }
}

/// zombie.radio.devices.DeviceData.generatePresets
pub fn generate_presets(cx: &mut Cx, d: &mut DeviceData) -> Result<(), Fail> {
    d.presets = match d.presets.take() {
        Some(mut p) => {
            p.presets.clear();
            Some(p)
        }
        None => DeviceData::new().presets,
    };
    let range = d.min_channel_range..=d.max_channel_range;
    if d.is_television {
        for (f, name) in channels(cx, "Television") {
            if range.contains(&f) {
                add_preset(d, name, f);
            }
        }
        return Ok(());
    }
    let mut chance = if d.two_way { 100 } else { 300 };
    if d.is_high_tier {
        chance = 800;
    }
    let mut lists = vec![("Emergency", chance)];
    let chance = if d.two_way { 100 } else { 800 };
    lists.push(("Radio", chance));
    if d.two_way {
        lists.push(("Amateur", chance));
    }
    if d.is_high_tier {
        lists.push(("Military", 10));
    }
    for (category, chance) in lists {
        for (f, name) in channels(cx, category) {
            if range.contains(&f) && cx.rand(|r| r.next(1000))? < chance {
                add_preset(d, name, f);
            }
        }
    }
    Ok(())
}

/// zombie.radio.devices.DeviceData.setRandomChannel
pub fn set_random_channel(cx: &mut Cx, d: &mut DeviceData) -> Result<(), Fail> {
    let presets = d.presets.as_ref().map_or(&[][..], |p| &p.presets);
    if presets.is_empty() {
        let (min, max) = (d.min_channel_range, d.max_channel_range);
        let c = cx.rand(|r| r.next_range(min, max))?;
        d.channel = c - c % 200;
    } else {
        let n = presets.len() as i32;
        let r = cx.rand(|r| r.next_range(0, n))?;
        d.channel = presets[r as usize].1;
    }
    Ok(())
}

fn use_delta(v: f32) -> f32 {
    v / 60.0
}
fn channel_range(v: i32, or: i32) -> i32 {
    if (200..=1_000_000).contains(&v) {
        v
    } else {
        or
    }
}
/// DeviceData.setPower, setDeviceVolume: a NaN stays one
fn unit(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Radio.getDeviceData of an item: the saved one, or the one zombie.scripting.objects.Item.InstanceItem sets up. One
/// object per item while anything holds it (`radio_devices`).
/// PLACEHOLDER: InstanceItem draws the presets and the channel when the item is made, here when Lua first asks.
pub fn item_device(cx: &mut Cx, item: &Item) -> Result<Rc<DeviceObject>, Fail> {
    if let Some(live) = radio_devices::live_item(cx.s, item) {
        // recipes change the saved one
        let changed = read_item(item, |i| {
            Ok(match &i.kind {
                ItemKind::Radio(_, r) => match &r.device_data {
                    Some(d) if *d != *live.data.borrow() => Some(d.clone()),
                    _ => None,
                },
                _ => None,
            })
        })?;
        if let Some(d) = changed {
            *live.data.borrow_mut() = d;
            live.push();
        }
        return Ok(live);
    }
    let saved = read_item(item, |i| {
        Ok(match &i.kind {
            ItemKind::Radio(_, r) => Some(r.device_data.clone()),
            _ => None,
        })
    })?;
    let (data, new) = match saved.ok_or_else(npe)? {
        Some(d) => (d, false),
        None => (script_device(cx, item)?, true),
    };
    let o = DeviceObject::new(data, Parent::Item(item.clone()));
    if new {
        o.keep(cx.s)?;
    }
    radio_devices::add_item_device(cx.s, &o);
    Ok(o)
}

/// The RADIO branch of zombie.scripting.objects.Item.InstanceItem
fn script_device(cx: &mut Cx, item: &Item) -> Result<DeviceData, Fail> {
    let mut d = with_script_and_all(cx.s, item, |_, s, _| {
        let mut d = DeviceData::new();
        if let Some(name) = script_str(s, "displayName") {
            d.device_name = name.to_owned();
        }
        d.two_way = script_bool(s, "twoWay");
        d.transmit_range = script_int(s, "transmitRange").max(0);
        d.mic_range = script_int(s, "micRange");
        d.base_volume_range = script_float(s, "baseVolumeRange");
        d.is_portable = script_bool(s, "isPortable");
        d.is_television = script_bool(s, "isTelevision");
        d.min_channel_range = channel_range(script_int(s, "minChannel"), 200);
        d.max_channel_range = channel_range(script_int(s, "maxChannel"), 1_000_000);
        d.is_battery_powered = script_bool(s, "usesBattery");
        d.is_high_tier = script_bool(s, "isHighTier");
        d.use_delta = use_delta(script_float(s, "useDelta"));
        d.media_type = script_int(s, "acceptMediaType") as i8;
        d.no_transmit = script_bool(s, "noTransmit");
        d
    })?;
    generate_presets(cx, &mut d)?;
    set_random_channel(cx, &mut d)?;
    Ok(d)
}

/// The DeviceData argument of `setDeviceData` (None: null)
pub fn device_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<DeviceObject>>, Fail> {
    arg(cf, i, DEVICE)
}

fn host(s: &JavaStatics) -> Option<Rc<AudioHost>> {
    s.state.audio.borrow().clone()
}

/// zombie.radio.devices.DeviceData.setSoundVolume
fn set_sound_volume(e: &mut FmodSoundEmitter, core: &SoundCore, sound: i64, volume: f32) {
    if !e.is_using_parameter(core, sound, "DeviceVolume") {
        e.set_volume(sound, volume);
    }
}

impl DeviceObject {
    pub fn new(data: DeviceData, parent: Parent) -> Rc<Self> {
        Rc::new(DeviceObject {
            data: RefCell::new(data),
            parent: RefCell::new(parent),
            presets: RefCell::default(),
            last_minute_stamp: Cell::new(-1),
            listen_cnt: Cell::new(0),
            last_recorded_distance: Cell::new(-1),
            signal_counter: Cell::new(0.0),
            sound_counter: Cell::new(0.0),
            next_static_sound: Cell::new(0.0),
            do_trigger_world_sound: Cell::new(false),
            playing_media: Cell::new(None),
            is_playing_media: Cell::new(false),
            media_line_index: Cell::new(0),
            line_counter: Cell::new(0.0),
            is_stopping_media: Cell::new(false),
            stop_media_counter: Cell::new(0.0),
            emitter: Cell::new(None),
            parameters: Cell::new(None),
            radio_loop_sound: Cell::new(0),
        })
    }
    /// zombie.vehicles.VehiclePart.createSignalDevice's new DeviceData(this)
    pub fn of_part(part: &Rc<VehiclePartObject>, data: Option<DeviceData>) -> Rc<Self> {
        // not `default()`: the original's constructor has values of its own
        #[allow(clippy::unwrap_or_default)]
        let data = data.unwrap_or_else(DeviceData::new);
        DeviceObject::new(data, Parent::Part(Rc::downgrade(part)))
    }
    /// zombie.radio.devices.DeviceData.getClone
    fn get_clone(&self) -> Rc<Self> {
        let c = DeviceObject::new(self.snapshot(), Parent::None);
        c.last_minute_stamp.set(self.last_minute_stamp.get());
        c.listen_cnt.set(self.listen_cnt.get());
        c.last_recorded_distance
            .set(self.last_recorded_distance.get());
        c.signal_counter.set(self.signal_counter.get());
        c.sound_counter.set(self.sound_counter.get());
        c.next_static_sound.set(self.next_static_sound.get());
        c.do_trigger_world_sound
            .set(self.do_trigger_world_sound.get());
        c.playing_media.set(self.playing_media.get());
        c.is_playing_media.set(self.is_playing_media.get());
        c.media_line_index.set(self.media_line_index.get());
        c.line_counter.set(self.line_counter.get());
        c.is_stopping_media.set(self.is_stopping_media.get());
        c.stop_media_counter.set(self.stop_media_counter.get());
        c.radio_loop_sound.set(self.radio_loop_sound.get());
        c
    }

    // ---- what is saved ----

    /// `presets` as Lua left them, into `data`
    fn pull(&self) {
        if let Some(p) = &*self.presets.borrow() {
            self.data.borrow_mut().presets = Some(p.saved());
        }
    }
    /// ... and back, after `data` changed
    fn push(&self) {
        if let (Some(live), Some(p)) = (&*self.presets.borrow(), &self.data.borrow().presets) {
            live.fill(p);
        }
    }
    /// What `DeviceData.save` writes
    pub fn snapshot(&self) -> DeviceData {
        self.pull();
        self.data.borrow().clone()
    }
    fn live_presets(&self) -> Option<Rc<PresetsObject>> {
        let mut live = self.presets.borrow_mut();
        if live.is_none() {
            *live = self.data.borrow().presets.as_ref().map(PresetsObject::new);
        }
        live.clone()
    }
    /// The state goes back to what is saved with the parent: the item, or the object of the square and of the world
    /// scene. A vehicle part's is read when the vehicle is saved.
    pub fn keep(&self, s: &Js) -> Result<(), Fail> {
        self.keep_in(s, true)
    }
    /// `scene`: the world scene is told too. shortcut: not of a battery that only drains (each time makes a new picture
    /// of the scene), so a save can have it fuller by what drained since the last change of the device.
    fn keep_in(&self, s: &Js, scene: bool) -> Result<(), Fail> {
        let parent = self.parent.borrow().clone();
        match parent {
            Parent::None | Parent::Part(_) => Ok(()),
            Parent::Item(item) => {
                let data = self.snapshot();
                write_item(&item_of(&item)?.place(), |i| {
                    if let ItemKind::Radio(_, r) = &mut i.kind {
                        r.device_data = Some(data);
                    }
                })
            }
            Parent::Iso(o) => {
                let Some(o) = o.upgrade() else {
                    return Ok(());
                };
                let class = ClassSave::WaveSignal(Some(self.snapshot()));
                if let Some(o) = &mut *o.loose.object.borrow_mut() {
                    o.save.get_or_insert_default().class = class;
                    return Ok(());
                }
                let (at, index) = (o.at, o.index.get());
                change_at(s, at, index, |o| {
                    o.save.get_or_insert_default().class = class.clone();
                })?;
                if scene {
                    let class = Box::new(class);
                    request(s, WorldRequest::Class { at, index, class });
                }
                Ok(())
            }
        }
    }

    // ---- the parent ----

    pub fn is_on(&self) -> bool {
        self.data.borrow().is_turned_on
    }
    fn is_iso_device(&self) -> bool {
        matches!(&*self.parent.borrow(), Parent::Iso(_))
    }
    fn is_inventory_device(&self) -> bool {
        matches!(&*self.parent.borrow(), Parent::Item(_))
    }
    fn is_vehicle_device(&self) -> bool {
        matches!(&*self.parent.borrow(), Parent::Part(_))
    }
    /// zombie.radio.devices.DeviceData.getIsoObject. NOT PORTED: the vehicle or the corpse an item lies in (null here)
    fn source(&self) -> Result<Option<Source>, Fail> {
        let parent = self.parent.borrow().clone();
        Ok(match parent {
            Parent::None => None,
            Parent::Iso(o) => o.upgrade().map(Source::object),
            Parent::Part(p) => {
                let Some(v) = p.upgrade().and_then(|p| p.vehicle.upgrade()) else {
                    return Ok(None);
                };
                let (x, y, z) = v.xyz();
                Some(Source {
                    at: [x, y, z],
                    character: false,
                    object: v.object(),
                })
            }
            Parent::Item(item) => match outermost_container(&item)? {
                None => None,
                Some(c) => match character_of(&c)? {
                    Some(p) => Some(Source::player(&p)),
                    None => parent_object(&c).map(Source::object),
                },
            },
        })
    }
    /// What the noise of the device is laid to in doReceiveSignal and updateSimple: an item's is the player's
    fn noise_source(&self, s: &Js) -> Result<Option<Source>, Fail> {
        if self.is_inventory_device() {
            return Ok(radio_devices::player(s).as_ref().map(Source::player));
        }
        self.source()
    }
    /// `parent.getSquare()`: that of an item is its player's
    fn square(&self) -> Result<Option<At>, Fail> {
        let parent = self.parent.borrow().clone();
        Ok(match parent {
            Parent::Item(item) => radio_devices::player_of_item(&item)?
                .map(|p| crate::zombie::lua::exposed_player::square_of(&p)),
            Parent::None => None,
            _ => self
                .source()?
                .map(|v| (fastfloor(v.at[0]), fastfloor(v.at[1]), fastfloor(v.at[2]))),
        })
    }
    fn in_room(&self, s: &Js, at: At) -> Result<bool, Fail> {
        with_tables(s, |g, _| {
            let q = g.get_grid_square(at.0, at.1, at.2);
            Ok(q.and_then(room_index).is_some())
        })
    }

    // ---- power ----

    /// zombie.radio.devices.DeviceData.canBePoweredHere
    fn can_be_powered_here(&self, cx: &mut Cx) -> Result<bool, Fail> {
        if self.data.borrow().is_battery_powered {
            return Ok(true);
        }
        let parent = self.parent.borrow().clone();
        if let Parent::Part(part) = parent {
            let part = part.upgrade().ok_or_else(npe)?;
            // VehiclePart.hasDevicePower: the vehicle's battery has charge
            return Ok(!part.is_inventory_item_uninstalled()
                && part.owner()?.get_battery_charge(cx)? > 0.0);
        }
        // `parent.getSquare().hasGridPower()` of no square is a NullPointerException there too
        let at = self.square()?.ok_or_else(npe)?;
        let grid = crate::zombie::lua::world_object::grid_power(cx.s, at)?;
        if crate::zombie::lua::object_power::have_electricity(cx.s, at)? {
            return Ok(true);
        }
        Ok(grid && self.in_room(cx.s, at)?)
    }
    /// zombie.radio.devices.DeviceData.setIsTurnedOnInternal
    pub fn turn_internal(&self, on: bool) {
        self.data.borrow_mut().is_turned_on = on;
        if !on {
            self.last_minute_stamp.set(-1);
        }
    }
    /// zombie.radio.devices.DeviceData.setIsTurnedOn
    pub fn set_is_turned_on(&self, cx: &mut Cx, on: bool) -> Result<(), Fail> {
        if self.can_be_powered_here(cx)? {
            let flat = {
                let d = self.data.borrow();
                d.is_battery_powered && !(d.power_delta > 0.0)
            };
            self.turn_internal(!flat && on);
        } else if self.is_on() {
            self.turn_internal(false);
        }
        self.keep(cx.s)?;
        if let Some(at) = self.square()? {
            crate::zombie::lua::generator::update_generator(cx.s, at)?;
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.setInitialPower
    fn set_initial_power(&self, cx: &Cx) {
        let now = Tick::new(cx).now;
        self.last_minute_stamp.set(now);
        let mut d = self.data.borrow_mut();
        d.power_delta = unit(d.power_delta - d.use_delta * now as f32);
    }

    // ---- the channel ----

    /// zombie.radio.devices.DeviceData.TriggerPlayerListening
    pub fn trigger_player_listening(&self, s: &Js) {
        let d = self.data.borrow();
        if d.is_turned_on {
            let mut r = s.state.radio.borrow_mut();
            r.radio
                .player_listens_channel(d.channel, true, d.is_television);
        }
    }
    /// zombie.radio.devices.DeviceData.setChannel(chan, setislistening)
    fn set_channel(&self, cx: &mut Cx, chan: i32, listening: bool) -> Result<(), Fail> {
        let tv = {
            let mut d = self.data.borrow_mut();
            if chan < d.min_channel_range || chan > d.max_channel_range {
                return Ok(());
            }
            d.channel = chan;
            d.is_television
        };
        let sound = if tv {
            "TelevisionZap"
        } else if self.is_vehicle_device() {
            "VehicleRadioZap"
        } else {
            "RadioZap"
        };
        self.play_sound(cx.s, sound, true)?;
        let looped = self.radio_loop_sound.get();
        if looped > 0 {
            self.with_emitter(cx.s, |e, core| e.stop_sound(core, looped));
            self.radio_loop_sound.set(0);
        }
        self.keep(cx.s)?;
        if listening {
            self.trigger_player_listening(cx.s);
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.isEmergencyBroadcast
    fn is_emergency_broadcast(&self, s: &JavaStatics) -> bool {
        let d = self.data.borrow();
        if d.is_television {
            return false;
        }
        let r = s.state.radio.borrow();
        let list = r.radio.names.get_channel_list("Emergency");
        list.is_some_and(|l| l.contains_key(&d.channel))
    }

    // ---- sounds ----

    fn with_emitter<R>(
        &self,
        s: &JavaStatics,
        f: impl FnOnce(&mut FmodSoundEmitter, &mut SoundCore) -> R,
    ) -> Option<R> {
        let (id, h) = (self.emitter.get()?, host(s)?);
        let mut a = h.system.borrow_mut();
        let (e, core) = a.emitter(id);
        Some(f(e, core))
    }
    /// zombie.radio.devices.DeviceData.playSoundSend and playSoundLocal(name, useDeviceVolume)
    fn play_sound(&self, s: &Js, name: &str, use_device_volume: bool) -> Result<i64, Fail> {
        let volume = if use_device_volume {
            self.data.borrow().device_volume
        } else {
            1.0
        };
        self.play_sound_at(s, name, volume)
    }
    /// zombie.radio.devices.DeviceData.playSound(name, volume, transmit)
    fn play_sound_at(&self, s: &Js, name: &str, volume: f32) -> Result<i64, Fail> {
        if host(s).is_none() {
            return Ok(0);
        }
        let source = self.source()?;
        self.set_emitter_and_pos(s, source.as_ref());
        let id = self.with_emitter(s, |e, core| {
            let id = e.play_sound(core, name);
            set_sound_volume(e, core, id, volume);
            id
        });
        Ok(id.unwrap_or(0))
    }
    /// zombie.radio.devices.DeviceData.setEmitterAndPos
    fn set_emitter_and_pos(&self, s: &JavaStatics, source: Option<&Source>) {
        let (Some(v), Some(h)) = (source, host(s)) else {
            return;
        };
        let centre = if !self.is_vehicle_device() && !v.character {
            0.5
        } else {
            0.0
        };
        let (x, y, z) = (
            v.at[0] + centre,
            v.at[1] + centre,
            fastfloor(v.at[2]) as f32,
        );
        let volume = self.data.borrow().device_volume;
        let mut a = h.system.borrow_mut();
        match self.emitter.get() {
            Some(id) => a.emitter(id).0.set_pos(x, y, z),
            None => {
                let id = a.get_free_emitter_at(x, y, z);
                a.take_ownership_of_emitter(id);
                // shortcut: the list of a device that is gone stays in SoundCore, some hundred bytes each
                let (list, _) = self.parameters.get().unwrap_or_else(|| {
                    let list = a.core.new_parameter_list();
                    let p = a.core.new_local_parameter("DeviceVolume");
                    a.core.list_add(list, p);
                    a.core.parameters[p].next = volume;
                    self.parameters.set(Some((list, p)));
                    (list, p)
                });
                a.emitter(id).0.parameter_updater = Some(list);
                self.emitter.set(Some(id));
            }
        }
        let looped = self.radio_loop_sound.get();
        if let (true, Some(id)) = (looped != 0, self.emitter.get()) {
            let (e, core) = a.emitter(id);
            set_sound_volume(e, core, looped, volume);
        }
    }
    /// zombie.radio.devices.DeviceData.cleanSoundsAndEmitter
    pub fn clean_sounds_and_emitter(&self, s: &JavaStatics) {
        self.clean(&s.state);
    }
    /// ... for a caller that has only the state
    pub fn clean(&self, state: &State) {
        let Some(id) = self.emitter.get() else {
            return;
        };
        if let Some(h) = state.audio.borrow().clone() {
            let mut a = h.system.borrow_mut();
            let (e, core) = a.emitter(id);
            e.stop_all(core);
            e.parameter_updater = None;
            a.return_ownership_of_emitter(id);
        }
        self.emitter.set(None);
        self.radio_loop_sound.set(0);
    }
    /// zombie.radio.devices.DeviceData.updateEmitter. Without sound there is no emitter.
    fn update_emitter(&self, s: &Js) -> Result<(), Fail> {
        let on = self.is_on();
        // nothing to stop and nothing to play
        if !on && self.emitter.get().is_none() {
            return Ok(());
        }
        let Some(h) = host(s) else {
            return Ok(());
        };
        let volume = self.data.borrow().device_volume;
        if let Some((list, p)) = self.parameters.get() {
            let mut a = h.system.borrow_mut();
            a.core.parameters[p].next = volume;
            a.core.list_update(list);
        }
        let source = self.source()?;
        // FMODParameterUtils.getClosestListenerDistanceSquared
        let dist_sq = source.as_ref().map_or(f32::MAX, |v| {
            let player = h.system.borrow().core.players[0];
            let player = player.filter(|p| p.has_square && !p.deaf);
            player.map_or(f32::MAX, |p| {
                let [x, y, z] = v.at;
                distance_to_squared_3d(p.x, p.y, p.z * 3.0, x, y, z * 3.0)
            })
        });
        if on && !(dist_sq > 256.0) {
            self.set_emitter_and_pos(s, source.as_ref());
            let vehicle = self.is_vehicle_device();
            let tv = self.data.borrow().is_television;
            let mut sound_name = "RadioTalk";
            if vehicle {
                sound_name = "VehicleRadioProgram";
            }
            if self.is_emergency_broadcast(s) {
                sound_name = "BroadcastEmergency";
            }
            let mut loop_sound = if tv {
                "TelevisionTestBeep"
            } else {
                "RadioStatic"
            };
            if vehicle {
                loop_sound = "VehicleRadioStatic";
            }
            let signal = self.signal_counter.get();
            self.with_emitter(s, |e, core| {
                let looped = &self.radio_loop_sound;
                if signal > 0.0 && !e.is_playing_name(sound_name) {
                    if looped.get() > 0 {
                        e.stop_sound(core, looped.get());
                    }
                    looped.set(e.play_sound(core, sound_name));
                    set_sound_volume(e, core, looped.get(), volume);
                }
                if looped.get() == 0 || (signal <= 0.0 && !e.is_playing_name(loop_sound)) {
                    if looped.get() > 0 {
                        e.stop_or_trigger_sound(core, looped.get());
                        if !tv {
                            // playSoundSend and playSoundLocal: the emitter is where it should be
                            let zap = if vehicle {
                                "VehicleRadioZap"
                            } else {
                                "RadioZap"
                            };
                            let id = e.play_sound(core, zap);
                            set_sound_volume(e, core, id, volume);
                        }
                    }
                    looped.set(e.play_sound(core, loop_sound));
                    set_sound_volume(e, core, looped.get(), volume);
                }
                e.tick(core);
            });
            return Ok(());
        }
        let button = self.with_emitter(s, |e, core| {
            let button = ["RadioButton", "TelevisionOff", "VehicleRadioButton"]
                .iter()
                .any(|n| e.is_playing_name(n));
            let looped = self.radio_loop_sound.get();
            if button && looped > 0 {
                e.stop_sound(core, looped);
            }
            button
        });
        if button == Some(true) {
            self.set_emitter_and_pos(s, source.as_ref());
            self.with_emitter(s, |e, core| e.tick(core));
        } else {
            self.clean_sounds_and_emitter(s);
        }
        Ok(())
    }

    // ---- the frame ----

    /// zombie.radio.devices.DeviceData.update
    pub fn update(&self, cx: &mut Cx, tick: Tick, player_in_range: bool) -> Result<(), Fail> {
        let now = tick.now;
        if self.last_minute_stamp.get() == -1 {
            self.last_minute_stamp.set(now);
        }
        if now > self.last_minute_stamp.get() {
            let diff = now - self.last_minute_stamp.replace(now);
            let count = (i64::from(self.listen_cnt.get()) + diff) as i32;
            let count = if count >= 10 { 0 } else { count };
            self.listen_cnt.set(count);
            if self.is_on() && player_in_range && (count == 0 || count == 5) {
                self.trigger_player_listening(cx.s);
            }
            let drains = {
                let mut d = self.data.borrow_mut();
                let drains = d.is_turned_on && d.is_battery_powered && d.power_delta > 0.0;
                if drains {
                    d.power_delta = unit(d.power_delta - d.use_delta * diff as f32);
                }
                drains
            };
            if drains {
                self.keep_in(cx.s, false)?;
            }
        }
        if self.is_on() {
            let flat = {
                let d = self.data.borrow();
                d.is_battery_powered && d.power_delta <= 0.0
            };
            if flat || !self.can_be_powered_here(cx)? {
                self.turn_internal(false);
                self.keep(cx.s)?;
            }
        }
        self.update_media_playing(cx, tick.multiplier)?;
        self.update_emitter(cx.s)?;
        self.update_simple(cx, tick.multiplier)
    }

    /// zombie.radio.devices.DeviceData.updateSimple
    fn update_simple(&self, cx: &mut Cx, multiplier: f32) -> Result<(), Fail> {
        for counter in [&self.signal_counter, &self.sound_counter] {
            if counter.get() >= 0.0 {
                counter.set(counter.get() - 1.25 * multiplier);
            }
        }
        if self.signal_counter.get() <= 0.0 && self.last_recorded_distance.get() >= 0 {
            self.last_recorded_distance.set(-1);
        }
        self.update_static_sounds(cx, multiplier)?;
        if self.do_trigger_world_sound.get() && self.sound_counter.get() <= 0.0 {
            let (on, volume, headphones) = {
                let d = self.data.borrow();
                (d.is_turned_on, d.device_volume, d.headphone_type)
            };
            if on && volume > 0.0 && (!self.is_inventory_device() || headphones < 0) {
                if let Some(v) = self.noise_source(cx.s)? {
                    self.world_sound(cx, v)?;
                }
            }
            self.do_trigger_world_sound.set(false);
            let more = cx.rand(|r| r.next_range(0, 300))?;
            self.sound_counter.set((300 + more) as f32);
        }
        Ok(())
    }
    /// WorldSoundManager.addSound and addSoundRepeating of the device's range and volume. NOT PORTED: what tells the two
    /// apart (`repeating`) and `stressHumans`.
    fn world_sound(&self, cx: &mut Cx, v: Source) -> Result<(), Fail> {
        let volume = (100.0 * self.data.borrow().device_volume) as i32;
        let range = self.get_device_sound_volume_range(cx.s)?;
        let [x, y, z] = v.at.map(fastfloor);
        cx.s.state
            .vehicles
            .add_world_sound([x, y, z], range, volume);
        crate::zombie::lua::fishing::world_sound(cx.s, cx.t, (x, y, z), (range, volume), v.object)
    }
    /// zombie.radio.devices.DeviceData.updateStaticSounds
    fn update_static_sounds(&self, cx: &mut Cx, multiplier: f32) -> Result<(), Fail> {
        if !self.is_on() {
            return Ok(());
        }
        let next = self.next_static_sound.get() - multiplier;
        self.next_static_sound.set(next);
        if next <= 0.0 {
            let parent = !matches!(&*self.parent.borrow(), Parent::None);
            if parent
                && self.signal_counter.get() <= 0.0
                && !self.data.borrow().no_transmit
                && !self.is_playing_media.get()
            {
                let bzzt = cx.rand(ZomboidRadio::get_random_bzzt_fzzt)?;
                self.add_device_text(cx, &DeviceText::plain(bzzt, [1.0; 3], -1))?;
                self.do_trigger_world_sound.set(true);
            }
            self.set_next_static_sound(cx)?;
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.setNextStaticSound
    fn set_next_static_sound(&self, cx: &mut Cx) -> Result<(), Fail> {
        let next = cx.rand(|r| r.next_float(250.0, 1500.0))?;
        self.next_static_sound.set(next);
        Ok(())
    }
    /// `parent.AddDeviceText`
    fn add_device_text(&self, cx: &mut Cx, text: &DeviceText) -> Result<(), Fail> {
        let parent = self.parent.borrow().clone();
        radio_devices::add_device_text(cx, &parent, self, text)
    }

    /// zombie.radio.devices.DeviceData.getDeviceVolumeRange
    pub fn get_device_volume_range(&self) -> i32 {
        let d = self.data.borrow();
        5 + (d.base_volume_range * d.device_volume) as i32
    }
    /// zombie.radio.devices.DeviceData.getDeviceSoundVolumeRange
    fn get_device_sound_volume_range(&self, s: &Js) -> Result<i32, Fail> {
        let (base, volume) = {
            let d = self.data.borrow();
            (d.base_volume_range, d.device_volume)
        };
        if self.is_vehicle_device() || matches!(&*self.parent.borrow(), Parent::None) {
            return Ok(5 + (base / 2.0 * volume) as i32);
        }
        let in_room = match self.square()? {
            Some(at) => self.in_room(s, at)?,
            None => false,
        };
        Ok(match (self.is_inventory_device(), in_room) {
            (true, true) => 3 + (base * 0.4 * volume) as i32,
            (true, false) => 5 + (base * volume) as i32,
            (false, true) => 3 + (base * 0.5 * volume) as i32,
            (false, false) => 5 + (base * 0.75 * volume) as i32,
        })
    }

    /// zombie.radio.devices.DeviceData.doReceiveSignal
    pub fn do_receive_signal(&self, cx: &mut Cx, distance: i32) -> Result<(), Fail> {
        if !self.is_on() {
            return Ok(());
        }
        self.last_recorded_distance.set(distance);
        let (volume, headphones) = {
            let d = self.data.borrow();
            (d.device_volume, d.headphone_type)
        };
        if volume > 0.0 && (self.is_iso_device() || headphones < 0) {
            let source = self.noise_source(cx.s)?;
            if let Some(v) = source.filter(|_| self.sound_counter.get() <= 0.0) {
                self.world_sound(cx, v)?;
                self.sound_counter.set(120.0);
            }
        }
        self.signal_counter.set(300.0);
        self.do_trigger_world_sound.set(true);
        self.set_next_static_sound(cx)
    }
    /// zombie.radio.devices.DeviceData.isReceivingSignal
    pub fn is_receiving_signal(&self) -> bool {
        self.signal_counter.get() > 0.0
    }

    // ---- tapes and discs ----

    pub fn is_playing_media(&self) -> bool {
        self.is_playing_media.get()
    }
    fn media_index(&self, s: &JavaStatics) -> Option<usize> {
        let index = self.data.borrow().media_index;
        if index < 0 {
            return None;
        }
        s.state
            .radio
            .borrow()
            .media
            .get_media_data_from_index(index)
    }
    /// zombie.radio.devices.DeviceData.StartPlayMedia with prePlayingMedia
    fn start_play_media(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.is_playing_media.get() || !self.is_on() || self.data.borrow().media_index < 0 {
            return Ok(());
        }
        self.playing_media.set(self.media_index(cx.s));
        if self.playing_media.get().is_some() {
            self.is_playing_media.set(true);
            self.media_line_index.set(0);
            self.line_counter.set(60.0 * 5.0 * 0.5);
            self.television_media_switch(cx)?;
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.StopPlayMedia with postPlayingMedia
    fn stop_play_media(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.playing_media.set(None);
        self.is_stopping_media.set(true);
        self.stop_media_counter.set(60.0 * 5.0 * 0.5);
        self.television_media_switch(cx)
    }
    /// zombie.radio.devices.DeviceData.televisionMediaSwitch: the first draw goes nowhere
    fn television_media_switch(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.data.borrow().media_type != 1 {
            return Ok(());
        }
        cx.rand(ZomboidRadio::get_random_bzzt_fzzt)?;
        let bzzt = cx.rand(ZomboidRadio::get_random_bzzt_fzzt)?;
        self.add_device_text(cx, &DeviceText::plain(bzzt, [0.5; 3], 0))?;
        self.play_sound(cx.s, "TelevisionZap", true).map(drop)
    }
    /// zombie.radio.devices.DeviceData.updateMediaPlaying
    fn update_media_playing(&self, cx: &mut Cx, multiplier: f32) -> Result<(), Fail> {
        if self.is_stopping_media.get() {
            let left = self.stop_media_counter.get() - 1.25 * multiplier;
            self.stop_media_counter.set(left);
            if left <= 0.0 {
                self.is_playing_media.set(false);
                self.is_stopping_media.set(false);
            }
            return Ok(());
        }
        if self.data.borrow().media_index < 0 || !self.is_playing_media.get() {
            return Ok(());
        }
        if !self.is_on() {
            return self.stop_play_media(cx);
        }
        let Some(media) = self.playing_media.get() else {
            return Ok(());
        };
        self.line_counter
            .set(self.line_counter.get() - 1.25 * multiplier);
        if !(self.line_counter.get() <= 0.0) {
            return Ok(());
        }
        let line = {
            let r = cx.s.state.radio.borrow();
            let m = r.media.media.get(media);
            m.and_then(|m| m.get_line(self.media_line_index.get()).cloned())
        };
        let Some(line) = line else {
            return self.stop_play_media(cx);
        };
        // MediaLineData.getTranslatedText
        let key = line.text.as_deref().ok_or_else(npe)?;
        let text = translator_get_text(cx.s, key, &[])?;
        self.line_counter.set(line_time(&text));
        self.add_device_text(
            cx,
            &DeviceText {
                line: &text,
                rgb: [line.r, line.g, line.b],
                guid: line.text.as_deref(),
                codes: line.codes.as_deref(),
                distance: 0,
            },
        )?;
        self.media_line_index.set(self.media_line_index.get() + 1);
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.addMediaItem
    fn add_media_item(&self, cx: &mut Cx, media: &Item) -> Result<(), Fail> {
        let (index, full_type) =
            read_item(media, |i| Ok((i.recorded_media_index, i.full_type.clone())))?;
        let (own, kind) = {
            let d = self.data.borrow();
            (d.media_index, d.media_type)
        };
        if own < 0 && index >= 0 && radio_devices::media_type(cx.s, index) == kind {
            if let Some(c) = container_of(item_of(media)?)? {
                do_remove_item(&c, media)?;
            }
            {
                let mut d = self.data.borrow_mut();
                d.media_index = index;
                d.media_item = Some(full_type);
            }
            self.keep(cx.s)?;
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.removeMediaItem
    fn remove_media_item(&self, cx: &mut Cx, inventory: &Item) -> Result<(), Fail> {
        let (index, item) = {
            let d = self.data.borrow();
            (d.media_index, d.media_item.clone())
        };
        if index < 0 {
            return Ok(());
        }
        let media = cx.create_item(&item.ok_or_else(npe)?)?.ok_or_else(npe)?;
        radio_devices::set_recorded_media_index(cx.s, &media, index)?;
        add_item(cx.s, cx.t, inventory, &media)?;
        if self.is_playing_media.get() {
            self.stop_play_media(cx)?;
        }
        {
            let mut d = self.data.borrow_mut();
            d.media_index = -1;
            d.media_item = None;
        }
        self.keep(cx.s)
    }

    // ---- battery and headphones ----

    /// zombie.radio.devices.DeviceData.addBattery
    fn add_battery(&self, cx: &mut Cx, bat: Option<Item>) -> Result<(), Fail> {
        let Some(bat) = bat.filter(|_| !self.data.borrow().has_battery) else {
            return Ok(());
        };
        if read_item(&bat, |i| Ok(i.full_type != "Base.Battery"))? {
            return Ok(());
        }
        let power = current_uses_float(cx.s, &bat)?;
        take_item(cx, &bat)?;
        {
            let mut d = self.data.borrow_mut();
            d.power_delta = power;
            d.has_battery = true;
        }
        self.keep(cx.s)
    }
    /// zombie.radio.devices.DeviceData.getBattery
    fn get_battery(&self, cx: &mut Cx, inventory: &Item) -> Result<(), Fail> {
        let (has, power) = {
            let d = self.data.borrow();
            (d.has_battery, d.power_delta)
        };
        if !has {
            return Ok(());
        }
        let bat = cx.create_item("Base.Battery")?.ok_or_else(npe)?;
        let uses = (max_uses(cx.s, &bat)? as f32 * power) as i32;
        set_current_uses(cx.s, &bat, uses)?;
        add_item(cx.s, cx.t, inventory, &bat)?;
        {
            let mut d = self.data.borrow_mut();
            d.power_delta = 0.0;
            d.has_battery = false;
        }
        self.keep(cx.s)
    }
    /// zombie.radio.devices.DeviceData.addHeadphones
    fn add_headphones(&self, cx: &mut Cx, item: &Item, container: bool) -> Result<(), Fail> {
        let kind = read_item(item, |i| {
            Ok(match i.full_type.as_str() {
                "Base.Headphones" => Some(0),
                "Base.Earbuds" => Some(1),
                _ => None,
            })
        })?;
        let none = self.data.borrow().headphone_type < 0;
        if let (true, Some(kind), true) = (none, kind, container) {
            take_item(cx, item)?;
            self.data.borrow_mut().headphone_type = kind;
            self.keep(cx.s)?;
        }
        Ok(())
    }
    /// zombie.radio.devices.DeviceData.addHeadphonesToInventory
    fn add_headphones_to_inventory(&self, cx: &mut Cx, inventory: &Item) -> Result<(), Fail> {
        let kind = self.data.borrow().headphone_type;
        if kind < 0 {
            return Ok(());
        }
        let name = match kind {
            0 => Some("Base.Headphones"),
            1 => Some("Base.Earbuds"),
            _ => None,
        };
        if let Some(name) = name {
            if let Some(item) = cx.create_item(name)? {
                add_item(cx.s, cx.t, inventory, &item)?;
            }
        }
        self.data.borrow_mut().headphone_type = -1;
        self.keep(cx.s)
    }

    /// zombie.radio.devices.DeviceData.canPlayerRemoteInteract
    fn can_player_remote_interact(&self, cx: &Cx, chr: &Rc<IsoPlayerObject>) -> Result<bool, Fail> {
        if !self.data.borrow().is_television {
            return Ok(false);
        }
        let Some(tv) = self.source()? else {
            return Ok(false);
        };
        // IsoGameCharacter.CanSee
        let (from, to) = (Source::player(chr).at.map(fastfloor), tv.at.map(fastfloor));
        let seen = with_tables(cx.s, |g, t| {
            Ok(line_clear(
                &t.sprites, &t.alias, g, from[0], from[1], from[2], to[0], to[1], to[2], false,
                10000, false,
            ))
        })?;
        if matches!(seen, TestResults::Blocked) {
            return Ok(false);
        }
        for primary in [true, false] {
            if let Some(item) = hand(chr, primary)? {
                if item_has_tag(cx.s, &item, "base:tvremote")? {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// How long a line of a tape stays: 6 ticks a character, within 1.5 and 5 seconds
fn line_time(text: &str) -> f32 {
    let time = text.encode_utf16().count() as f32 / 10.0 * 60.0;
    time.clamp(60.0 * 1.5, 60.0 * 5.0)
}

/// `container.DoRemoveItem(item)` of addBattery and addHeadphones, after an item on the ground left its square
fn take_item(cx: &mut Cx, item: &Item) -> Result<(), Fail> {
    let Some(c) = container_of(item_of(item)?)? else {
        return Ok(());
    };
    if write_container(&c, |c| c.r#type == "floor")? {
        if let Some(w) = world_item(item)? {
            crate::zombie::lua::floor_items::transmit_remove(cx.s, cx.t, &w)?;
        }
    }
    do_remove_item(&c, item)
}

// ---- Lua ----

macro_rules! m {
    ($($count:pat_param)|+, |$o:ident, $cx:ident, $cf:ident, $n:ident| $e:expr) => {{
        let f: Imp = |s, t, $cf, $n| {
            let $n = $n - 1;
            if !matches!($n, $($count)|+) {
                want_args($n + 1, true, -1)?;
            }
            let u = this::<DeviceObject>($cf)?;
            let $o = u.as_any().downcast_ref::<DeviceObject>().ok_or_else(npe)?;
            #[allow(unused_variables)]
            let $cx = &mut Cx { s, t };
            $e
        };
        f
    }};
}
macro_rules! get {
    ($ret:ident, |$d:ident| $e:expr) => {
        m!(0, |o, cx, cf, _n| {
            let v = {
                let $d = o.data.borrow();
                $e
            };
            $ret(cf, v)
        })
    };
}
macro_rules! set {
    ($arg:ident, |$d:ident, $v:ident| $e:expr) => {
        m!(1, |o, cx, cf, _n| {
            let $v = $arg(cf, 1)?;
            {
                let mut $d = o.data.borrow_mut();
                $e;
            }
            o.keep(cx.s)?;
            Ok(0)
        })
    };
}
/// Runs `$e` on a copy of the data with the presets as they are, then puts it back.
macro_rules! draw {
    (|$cx:ident, $d:ident| $e:expr) => {
        m!(0, |o, $cx, _cf, _n| {
            let mut data = o.snapshot();
            {
                let $d = &mut data;
                $e
            }
            *o.data.borrow_mut() = data;
            o.push();
            o.keep($cx.s)?;
            Ok(0)
        })
    };
}

fn value_arg(cf: &FrameRef, i: i32) -> Result<Option<Item>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => Ok(Some(u)),
        o => Err(type_error("Object", &o)),
    }
}

pub fn method(name: &str) -> Option<Imp> {
    Some(match name {
        "getDeviceName" => m!(0, |o, cx, cf, _n| {
            let v = o.data.borrow().device_name.clone();
            ret_str(cf, Some(&v))
        }),
        "getIsTwoWay" => get!(ret_bool, |d| d.two_way),
        "getTransmitRange" => get!(ret_int, |d| d.transmit_range),
        "getMicRange" => get!(ret_int, |d| d.mic_range),
        "getMicIsMuted" => get!(ret_bool, |d| d.mic_is_muted),
        "getBaseVolumeRange" => get!(ret_float, |d| d.base_volume_range),
        "getDeviceVolume" => get!(ret_float, |d| d.device_volume),
        "getIsPortable" => get!(ret_bool, |d| d.is_portable),
        "getIsTelevision" | "isTelevision" => get!(ret_bool, |d| d.is_television),
        "getIsHighTier" => get!(ret_bool, |d| d.is_high_tier),
        "getIsTurnedOn" => get!(ret_bool, |d| d.is_turned_on),
        "getChannel" => get!(ret_int, |d| d.channel),
        "getMinChannelRange" => get!(ret_int, |d| d.min_channel_range),
        "getMaxChannelRange" => get!(ret_int, |d| d.max_channel_range),
        "getIsBatteryPowered" => get!(ret_bool, |d| d.is_battery_powered),
        "getHasBattery" => get!(ret_bool, |d| d.has_battery),
        "getPower" => get!(ret_float, |d| d.power_delta),
        "getUseDelta" => get!(ret_float, |d| d.use_delta),
        "getHeadphoneType" => get!(ret_int, |d| d.headphone_type),
        "getMediaIndex" => get!(ret_int, |d| i32::from(d.media_index)),
        "getMediaType" => get!(ret_int, |d| i32::from(d.media_type)),
        "hasMedia" => get!(ret_bool, |d| d.media_index >= 0),
        "isNoTransmit" => get!(ret_bool, |d| d.no_transmit),
        "isPlayingMedia" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.is_playing_media.get())),
        "isReceivingSignal" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.is_receiving_signal())),
        "getLastRecordedDistance" => {
            m!(0, |o, cx, cf, _n| ret_int(
                cf,
                o.last_recorded_distance.get()
            ))
        }
        "getDeviceVolumeRange" => {
            m!(0, |o, cx, cf, _n| ret_int(cf, o.get_device_volume_range()))
        }
        "getDeviceSoundVolumeRange" => m!(0, |o, cx, cf, _n| {
            ret_int(cf, o.get_device_sound_volume_range(cx.s)?)
        }),
        "isEmergencyBroadcast" => {
            m!(0, |o, cx, cf, _n| ret_bool(
                cf,
                o.is_emergency_broadcast(cx.s)
            ))
        }
        "isVehicleDevice" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.is_vehicle_device())),
        "isInventoryDevice" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.is_inventory_device())),
        "isIsoDevice" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.is_iso_device())),
        "setDeviceName" => set!(string_arg_nn, |d, v| d.device_name = v),
        "setIsTwoWay" => set!(bool_arg, |d, v| d.two_way = v),
        "setTransmitRange" => set!(int_arg, |d, v| d.transmit_range = v.max(0)),
        "setMicRange" => set!(int_arg, |d, v| d.mic_range = v),
        "setMicIsMuted" => set!(bool_arg, |d, v| d.mic_is_muted = v),
        "setBaseVolumeRange" => set!(float_arg, |d, v| d.base_volume_range = v),
        "setDeviceVolume" | "setDeviceVolumeRaw" => {
            set!(float_arg, |d, v| d.device_volume = unit(v))
        }
        "setIsPortable" => set!(bool_arg, |d, v| d.is_portable = v),
        "setIsTelevision" => set!(bool_arg, |d, v| d.is_television = v),
        "setIsHighTier" => set!(bool_arg, |d, v| d.is_high_tier = v),
        "setMinChannelRange" => {
            set!(int_arg, |d, v| d.min_channel_range = channel_range(v, 200))
        }
        "setMaxChannelRange" => {
            set!(int_arg, |d, v| d.max_channel_range =
                channel_range(v, 1_000_000))
        }
        "setIsBatteryPowered" => set!(bool_arg, |d, v| d.is_battery_powered = v),
        "setHasBattery" => set!(bool_arg, |d, v| d.has_battery = v),
        "setPower" => set!(float_arg, |d, v| d.power_delta = unit(v)),
        "setUseDelta" => set!(float_arg, |d, v| d.use_delta = use_delta(v)),
        "setHeadphoneType" => set!(int_arg, |d, v| d.headphone_type = v),
        "setMediaType" => set!(int_arg, |d, v| d.media_type = v as i8),
        "setMediaIndex" => set!(int_arg, |d, v| d.media_index = v as i16),
        "setNoTransmit" => set!(bool_arg, |d, v| d.no_transmit = v),
        "setChannelRaw" => set!(int_arg, |d, v| d.channel = v),
        // setChannel(c), setChannel(c, setislistening)
        "setChannel" => m!(1 | 2, |o, cx, cf, n| {
            let listening = n == 1 || bool_arg(cf, 2)?;
            o.set_channel(cx, int_arg(cf, 1)?, listening)?;
            Ok(0)
        }),
        "TriggerPlayerListening" => m!(1, |o, cx, cf, _n| {
            bool_arg(cf, 1)?;
            o.trigger_player_listening(cx.s);
            Ok(0)
        }),
        "generatePresets" => draw!(|cx, d| generate_presets(cx, d)?),
        "setRandomChannel" => draw!(|cx, d| set_random_channel(cx, d)?),
        "addEmergencyChannel" => draw!(|cx, d| {
            if !d.is_television {
                for (f, name) in channels(cx, "Emergency") {
                    add_preset(d, name, f);
                }
            }
        }),
        "getDevicePresets" => m!(0, |o, cx, cf, _n| ret_opt(cf, o.live_presets())),
        "setDevicePresets" => m!(1, |o, cx, cf, _n| {
            let p = arg::<PresetsObject>(cf, 1, PRESETS)?.unwrap_or_else(|| {
                PresetsObject::new(&DevicePresets {
                    max_presets: 10,
                    presets: Vec::new(),
                })
            });
            *o.presets.borrow_mut() = Some(p);
            o.keep(cx.s)?;
            Ok(0)
        }),
        "cloneDevicePresets" => m!(1, |o, cx, cf, _n| {
            let from = arg::<PresetsObject>(cf, 1, PRESETS)?;
            let mut d = o.snapshot();
            // cleared before it is read, as there: of its own presets nothing is left
            d.presets.as_mut().ok_or_else(npe)?.presets.clear();
            let own = o.presets.borrow().clone();
            let same = matches!((&from, &own), (Some(a), Some(b)) if Rc::ptr_eq(a, b));
            for (name, f) in from
                .filter(|_| !same)
                .map_or_else(Vec::new, |p| p.saved().presets)
            {
                add_preset(&mut d, name, f);
            }
            *o.data.borrow_mut() = d;
            o.push();
            o.keep(cx.s)?;
            Ok(0)
        }),
        "getClone" => m!(0, |o, cx, cf, _n| ret(cf, ud(o.get_clone()))),
        // a server's, and nothing in single player; the presets Lua edited go to the save here
        "transmitPresets" | "transmitBatteryChange" | "transmitBatteryChangeServer" => {
            m!(0, |o, cx, _cf, _n| {
                o.keep(cx.s)?;
                Ok(0)
            })
        }
        "canBePoweredHere" => m!(0, |o, cx, cf, _n| ret_bool(cf, o.can_be_powered_here(cx)?)),
        "setIsTurnedOn" => m!(1, |o, cx, cf, _n| {
            o.set_is_turned_on(cx, bool_arg(cf, 1)?)?;
            Ok(0)
        }),
        "setTurnedOnRaw" => m!(1, |o, cx, cf, _n| {
            o.turn_internal(bool_arg(cf, 1)?);
            o.keep(cx.s)?;
            Ok(0)
        }),
        "setInitialPower" => m!(0, |o, cx, _cf, _n| {
            o.set_initial_power(cx);
            o.keep(cx.s)?;
            Ok(0)
        }),
        "addBattery" => m!(1, |o, cx, cf, _n| {
            o.add_battery(cx, value_arg(cf, 1)?)?;
            Ok(0)
        }),
        "getBattery" => m!(1, |o, cx, cf, _n| {
            o.get_battery(cx, &value_arg(cf, 1)?.ok_or_else(npe)?)?;
            Ok(0)
        }),
        "addHeadphones" => m!(2, |o, cx, cf, _n| {
            let item = value_arg(cf, 1)?.ok_or_else(npe)?;
            o.add_headphones(cx, &item, value_arg(cf, 2)?.is_some())?;
            Ok(0)
        }),
        "addHeadphonesToInventory" => m!(1, |o, cx, cf, _n| {
            o.add_headphones_to_inventory(cx, &value_arg(cf, 1)?.ok_or_else(npe)?)?;
            Ok(0)
        }),
        "addMediaItem" => m!(1, |o, cx, cf, _n| {
            o.add_media_item(cx, &value_arg(cf, 1)?.ok_or_else(npe)?)?;
            Ok(0)
        }),
        "removeMediaItem" => m!(1, |o, cx, cf, _n| {
            o.remove_media_item(cx, &value_arg(cf, 1)?.ok_or_else(npe)?)?;
            Ok(0)
        }),
        "getMediaData" => m!(0, |o, cx, cf, _n| {
            let at = o.media_index(cx.s);
            let v = crate::zombie::lua::exposed_radio::media_value(cx.s, at);
            ret(cf, v)
        }),
        "StartPlayMedia" => m!(0, |o, cx, _cf, _n| {
            o.start_play_media(cx)?;
            Ok(0)
        }),
        "StopPlayMedia" => m!(0, |o, cx, _cf, _n| {
            o.stop_play_media(cx)?;
            Ok(0)
        }),
        "playSoundSend" | "playSoundLocal" => m!(2, |o, cx, cf, _n| {
            let use_device_volume = bool_arg(cf, 2)?;
            o.play_sound(cx.s, &string_arg_nn(cf, 1)?, use_device_volume)?;
            Ok(0)
        }),
        // playSound(name, volume, transmit)
        "playSound" => m!(3, |o, cx, cf, _n| {
            let volume = float_arg(cf, 2)?;
            o.play_sound_at(cx.s, &string_arg_nn(cf, 1)?, volume)?;
            Ok(0)
        }),
        "stopOrTriggerSoundByName" => m!(1, |o, cx, cf, _n| {
            let name = string_arg_nn(cf, 1)?;
            o.with_emitter(cx.s, |e, core| e.stop_or_trigger_sound_by_name(core, &name));
            Ok(0)
        }),
        "cleanSoundsAndEmitter" => m!(0, |o, cx, _cf, _n| {
            o.clean_sounds_and_emitter(cx.s);
            Ok(0)
        }),
        "getEmitter" => m!(0, |o, cx, cf, _n| {
            let v = o
                .emitter
                .get()
                .and_then(|id| Some(host(cx.s)?.emitter_object(id)));
            ret(cf, v.unwrap_or(Object::Nil))
        }),
        "getIsoObject" => m!(0, |o, cx, cf, _n| {
            let v = o.source()?;
            ret(cf, v.map_or(Object::Nil, |v| v.object))
        }),
        "canPlayerRemoteInteract" => m!(1, |o, cx, cf, _n| {
            let Some(chr) = value_arg(cf, 1)? else {
                return ret_bool(cf, false);
            };
            let p = chr.as_any().downcast_ref::<IsoPlayerObject>();
            let p = p.and_then(|p| p.inventory.owner.upgrade());
            let Some(p) = p else {
                return Err(type_error("IsoGameCharacter", &Object::Userdata(chr)));
            };
            ret_bool(cf, o.can_player_remote_interact(cx, &p)?)
        }),
        "getParent" => m!(0, |o, cx, cf, _n| {
            let parent = o.parent.borrow().clone();
            let v = match parent {
                Parent::None => Object::Nil,
                Parent::Item(i) => Object::Userdata(i),
                Parent::Part(p) => p.upgrade().map_or(Object::Nil, ud),
                Parent::Iso(i) => i.upgrade().map_or(Object::Nil, ud),
            };
            ret(cf, v)
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presets(max: i32) -> Rc<PresetsObject> {
        PresetsObject::new(&DevicePresets {
            max_presets: max,
            presets: vec![("A".into(), 90000)],
        })
    }

    #[test]
    fn a_preset_is_added_once_and_up_to_the_most() {
        let p = presets(2);
        let add = |n: &str, f| p.add_preset(Some(n.into()), f).is_ok();
        assert!(
            add("B", 90000) && add("A", 91000),
            "same frequency, same name"
        );
        assert_eq!(p.saved().presets.len(), 1);
        assert!(add("B", 91000) && add("C", 92000));
        let names: Vec<_> = p.saved().presets.into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["A", "B"]);
    }

    #[test]
    fn the_presets_lua_edits_are_the_ones_saved() {
        let mut data = DeviceData::new();
        data.presets = Some(presets(10).saved());
        let d = DeviceObject::new(data, Parent::None);
        let Some(live) = d.live_presets() else {
            panic!("no presets");
        };
        let _ = live.entry(0, |e| e.frequency.set(95000));
        let _ = live.with_list(|l| l.push(EntryObject::object(Some("New".into()), 96000)));
        let saved = d.snapshot().presets.map(|p| p.presets);
        let want = [("A".to_string(), 95000), ("New".to_string(), 96000)];
        assert_eq!(saved.as_deref(), Some(&want[..]));
    }

    /// DeviceData.updateMediaPlaying: 6 ticks a character, not under 90 nor over 300
    #[test]
    fn a_line_of_a_tape_stays_by_its_length() {
        assert_eq!(line_time("short"), 90.0);
        assert_eq!(line_time(&"x".repeat(30)), 180.0);
        assert_eq!(line_time(&"x".repeat(80)), 300.0);
    }
}
