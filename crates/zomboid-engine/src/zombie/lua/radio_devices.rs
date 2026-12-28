//! The radios and televisions of the running game: `ZomboidRadio.devices` and `broadcastDevices`
//! (`RegisterDevice`, `SendTransmission`, `DistributeTransmission`, the player's own speech on a two-way radio),
//! zombie.iso.objects.IsoWaveSignal with IsoRadio and IsoTelevision (their frame, their text, the screen and the light of a
//! television), what zombie.vehicles.VehiclePart and zombie.inventory.types.Radio do as WaveSignalDevice, and
//! IsoGameCharacter.radioEquipedCheck. The device itself: `vehicles::device`.
//!
//! NOT PORTED: the chat window's radio messages (`ChatManager.showRadioMessage`, `showStaticRadioSound`), which single
//! player does not show, and `ChatElement`'s talker type.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::exposed_doors::{map_object, object_at, on, room_index, with_room, At};
use super::exposed_methods::{
    float_arg, int_arg, npe, ret, ret_bool, ret_int, string_arg, type_error, ud, want_args,
    ArrayListObject, State,
};
use super::exposed_player::{has_trait, with_tables, IsoPlayerObject, MapObjectObject};
use super::exposed_sprites::with_sprites;
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::{container_of, hand, item_of, not_ported, read_item};
use super::overhead_text::{chat, with_overhead};
use super::vehicles::device::{
    generate_presets, item_device, java_bucket, set_random_channel, DeviceObject, Parent, Tick,
};
use super::vehicles::part::{Item, VehiclePartObject};
use super::vehicles::vehicle::VehicleObject;
use super::vehicles::Cx;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::chat::chat_element::{
    get_scramble_value, player_within_bounds, ChatElement, Hearing, LineSettings,
};
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::lighting_lights::Lamp;
use crate::zombie::iso::sprite::iso_sprite::get_sprite_offset;
use crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use crate::zombie::radio::devices::device_data::DeviceData;
use crate::zombie::radio::zomboid_radio::{is_static_sound, weather_interference, ZomboidRadio};
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::ui::ui_font::UIFont;

type Js = Rc<JavaStatics>;

/// The arguments of `WaveSignalDevice.AddDeviceText`
pub struct DeviceText<'a> {
    pub line: &'a str,
    pub rgb: [f32; 3],
    pub guid: Option<&'a str>,
    pub codes: Option<&'a str>,
    pub distance: i32,
}

impl<'a> DeviceText<'a> {
    pub fn plain(line: &'a str, rgb: [f32; 3], distance: i32) -> Self {
        DeviceText {
            line,
            rgb,
            guid: None,
            codes: None,
            distance,
        }
    }
}

/// The arguments of `ZomboidRadio.SendTransmission`
struct Signal {
    source: (i32, i32),
    channel: i32,
    msg: String,
    guid: Option<String>,
    codes: Option<String>,
    rgb: [f32; 3],
    strength: i32,
    is_tv: bool,
}

/// `IsoTelevision.Screens`; DEFAULTSCREEN is never set
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Screen {
    #[default]
    Off,
    Test,
    Alternate,
}

/// The fields of IsoTelevision and the light of IsoWaveSignal
#[derive(Default)]
struct Television {
    /// `cacheObjectSprite`
    cached: Option<SpriteRef>,
    has_setup_screens: bool,
    /// the names of `screenSprites`
    screens: Vec<String>,
    current: Screen,
    /// the picture of `current`
    shown: Option<String>,
    sprite_index: usize,
    facing: Option<D>,
    tick_is_light_update: bool,
    /// `lightSource`
    light: Option<Lamp>,
    light_update_cnt: f32,
    next_light_update: f32,
}

enum Owner {
    Part(Weak<VehiclePartObject>),
    Iso(Rc<MapObjectObject>),
}

/// A WaveSignalDevice that is no item: an IsoWaveSignal or a vehicle's radio
pub struct Wave {
    owner: Owner,
    /// `deviceData` of an IsoWaveSignal; a part has its own
    device: RefCell<Option<Rc<DeviceObject>>>,
    /// `chatElement`: made by the first line it hears (the original's constructor makes it)
    chat: RefCell<Option<ChatElement>>,
    /// it is in ChatElement.renderBatch
    batched: Cell<bool>,
    /// `hasPlayerInRange`
    in_range: Cell<bool>,
    tv: Option<RefCell<Television>>,
}

impl Wave {
    fn new(owner: Owner, tv: bool) -> Wave {
        Wave {
            owner,
            device: RefCell::default(),
            chat: RefCell::default(),
            batched: Cell::default(),
            in_range: Cell::default(),
            tv: tv.then(RefCell::default),
        }
    }
    /// getDeviceData
    fn device(&self) -> Option<Rc<DeviceObject>> {
        match &self.owner {
            Owner::Part(p) => p.upgrade()?.device.borrow().clone(),
            Owner::Iso(_) => self.device.borrow().clone(),
        }
    }
    fn is_part(&self, part: &Rc<VehiclePartObject>) -> bool {
        matches!(&self.owner, Owner::Part(p) if std::ptr::eq(p.as_ptr(), Rc::as_ptr(part)))
    }
    fn is_iso(&self, o: &MapObjectObject) -> bool {
        matches!(&self.owner, Owner::Iso(i) if std::ptr::eq(Rc::as_ptr(i), o))
    }
    fn object(&self) -> Object {
        match &self.owner {
            Owner::Part(p) => p.upgrade().map_or(Object::Nil, ud),
            Owner::Iso(o) => ud(o.clone()),
        }
    }
    /// getX, getY, getZ
    fn at(&self) -> Option<[f32; 3]> {
        match &self.owner {
            Owner::Part(p) => {
                let (x, y, z) = p.upgrade()?.vehicle.upgrade()?.xyz();
                Some([x, y, z])
            }
            Owner::Iso(o) => Some([o.at.0 as f32, o.at.1 as f32, o.at.2 as f32]),
        }
    }
    /// The chunk of an IsoWaveSignal
    fn chunk(&self) -> Option<(i32, i32)> {
        match &self.owner {
            Owner::Part(_) => None,
            Owner::Iso(o) => Some((o.at.0.div_euclid(8), o.at.1.div_euclid(8))),
        }
    }
    fn has_chat(&self) -> bool {
        let chat = self.chat.borrow();
        chat.as_ref().is_some_and(|c| c.has_chat_to_display)
    }
}

/// Which of the player's items radioEquipedCheck remembers: `backCache`, `activeHotbarRadioCache`,
/// `secondaryHandCache`, `primaryHandCache`, in the order it looks at them
const SECONDARY: usize = 2;
const PRIMARY: usize = 3;

#[derive(Default)]
pub struct RadioDevices {
    /// `ZomboidRadio.devices`
    devices: RefCell<Vec<Rc<Wave>>>,
    /// `ZomboidRadio.broadcastDevices`
    broadcast: RefCell<Vec<Rc<Wave>>>,
    /// The IsoWaveSignals Lua made that are on no square yet, or not any more
    loose: RefCell<Vec<Rc<Wave>>>,
    /// Those of a chunk that was read again, until its objects are there: they go on as they were
    replaced: RefCell<Vec<Rc<Wave>>>,
    /// Put on a square since the last frame
    placed: RefCell<Vec<Rc<dyn Userdata>>>,
    /// The device of each radio item that Lua or the player uses: one object per item
    items: RefCell<Vec<Rc<DeviceObject>>>,
    /// IsoGameCharacter.equipedRadio
    equiped: RefCell<Option<Item>>,
    caches: RefCell<[Option<Item>; 4]>,
    /// `IsoWaveSignal.deviceDataCache`
    templates: RefCell<HashMap<String, DeviceData>>,
}

fn is_radio(item: &Item) -> bool {
    read_item(item, |i| Ok(matches!(i.kind, ItemKind::Radio(..)))).unwrap_or(false)
}

fn same(a: &Option<Item>, b: &Option<Item>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// IsoPlayer.players[0]
pub(super) fn player(s: &JavaStatics) -> Option<Rc<IsoPlayerObject>> {
    let p = s.state.iso_players.borrow().first().cloned().flatten();
    let Some(Object::Userdata(u)) = p else {
        return None;
    };
    let p = u.as_any().downcast_ref::<IsoPlayerObject>()?;
    p.inventory.owner.upgrade()
}

fn position(p: &IsoPlayerObject) -> [f32; 3] {
    let p = p.player.borrow();
    let m = &p.character.moving;
    [m.x, m.y, m.z]
}

/// zombie.inventory.types.Radio.getPlayer: the parent of its container is the player (not that of a bag they carry)
pub(super) fn player_of_item(item: &Item) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let c = container_of(item_of(item)?)?;
    Ok(c.and_then(|c| {
        let inv = c
            .as_any()
            .downcast_ref::<super::exposed_player::PlayerInventoryObject>()?;
        inv.owner.upgrade()
    }))
}

// ---- the devices of the items ----

/// The live DeviceData of an item, if there is one
pub(super) fn live_item(s: &JavaStatics, item: &Item) -> Option<Rc<DeviceObject>> {
    let all = s.state.radio_devices.items.borrow();
    let found = all
        .iter()
        .find(|d| matches!(&*d.parent.borrow(), Parent::Item(i) if Rc::ptr_eq(i, item)));
    found.cloned()
}

pub(super) fn add_item_device(s: &JavaStatics, d: &Rc<DeviceObject>) {
    s.state.radio_devices.items.borrow_mut().push(d.clone());
}

/// zombie.inventory.types.Radio.setDeviceData
fn set_item_device(cx: &mut Cx, item: &Item, data: Option<Rc<DeviceObject>>) -> Result<(), Fail> {
    if let Some(old) = live_item(cx.s, item) {
        old.clean_sounds_and_emitter(cx.s);
        let mut all = cx.s.state.radio_devices.items.borrow_mut();
        all.retain(|d| !Rc::ptr_eq(d, &old));
    }
    let d = data.unwrap_or_else(|| DeviceObject::new(DeviceData::new(), Parent::None));
    *d.parent.borrow_mut() = Parent::Item(item.clone());
    add_item_device(cx.s, &d);
    d.keep(cx.s)
}

/// zombie.characters.IsoGameCharacter.getEquipedRadio
fn equiped_device(cx: &mut Cx) -> Result<Option<Rc<DeviceObject>>, Fail> {
    let item = cx.s.state.radio_devices.equiped.borrow().clone();
    item.map(|i| item_device(cx, &i)).transpose()
}

/// zombie.inventory.ItemContainer.getFirstActiveHotbarRadio. shortcut: the first in the order they were attached, not
/// in that of the inventory, which differs with two radios on in the hotbar
fn first_active_hotbar_radio(p: &IsoPlayerObject) -> Result<Option<Item>, Fail> {
    for (_, item) in p.actions.attached.borrow().iter() {
        let on = read_item(item, |i| {
            let on = match &i.kind {
                ItemKind::Radio(_, r) => r.device_data.as_ref().is_some_and(|d| d.is_turned_on),
                _ => false,
            };
            Ok(on && i.attached_slot > -1)
        })?;
        if on {
            return Ok(Some(item.clone()));
        }
    }
    Ok(None)
}

/// zombie.characters.IsoGameCharacter.radioEquipedCheck
fn radio_equiped_check(cx: &mut Cx, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let back = ResourceLocation::of("base:back").map_err(|_| npe())?;
    let now = [
        super::item_wear::worn_at(p, Some(&back))?,
        first_active_hotbar_radio(p)?,
        hand(p, false)?,
        hand(p, true)?,
    ];
    let s = cx.s;
    let r = &s.state.radio_devices;
    for i in 0..now.len() {
        if same(&now[i], &r.caches.borrow()[i]) {
            continue;
        }
        r.caches.borrow_mut()[i].clone_from(&now[i]);
        let equiped = r.equiped.borrow().clone();
        let radio = now[i].as_ref().is_some_and(is_radio);
        if radio && (i != SECONDARY || equiped.is_none() || !same(&equiped, &now[PRIMARY])) {
            r.equiped.borrow_mut().clone_from(&now[i]);
        } else if equiped.is_some() && !(0..4).any(|j| j != i && same(&equiped, &now[j])) {
            if let Some(d) = equiped.as_ref().and_then(|e| live_item(s, e)) {
                d.clean_sounds_and_emitter(s);
            }
            *r.equiped.borrow_mut() = None;
        }
    }
    Ok(())
}

/// zombie.inventory.types.Radio.update of the items in use. shortcut: what a radio nobody holds was doing (its static,
/// its last signal) is forgotten, except a tape that plays
fn update_items(cx: &mut Cx, tick: Tick) -> Result<(), Fail> {
    let r = &cx.s.state.radio_devices;
    let equiped = r.equiped.borrow().clone();
    if let Some(d) = equiped_device(cx)? {
        d.update(cx, tick, true)?;
    }
    let mut all = r.items.borrow_mut();
    all.retain(|d| {
        let Parent::Item(item) = &*d.parent.borrow() else {
            return false;
        };
        if equiped.as_ref().is_some_and(|e| Rc::ptr_eq(e, item)) {
            return true;
        }
        d.clean_sounds_and_emitter(cx.s);
        Rc::strong_count(d) > 1 || d.is_playing_media()
    });
    Ok(())
}

// ---- IsoWaveSignal ----

/// zombie.iso.objects.IsoWaveSignal.init(false) for a sprite with the property `CustomItem` (None: without)
pub(super) fn init_device(
    cx: &mut Cx,
    custom: Option<String>,
    radio: bool,
) -> Result<DeviceData, Fail> {
    let data = match custom {
        Some(c) => clone_device_data_from_item(cx, &c)?,
        None => None,
    };
    let Some(mut d) = data else {
        return Ok(DeviceData::new());
    };
    generate_presets(cx, &mut d)?;
    d.device_volume = cx.rand(|r| r.next_float(0.1, 1.0))?;
    set_random_channel(cx, &mut d)?;
    let on = cx.rand(|r| r.next(100))? <= 35;
    if on && cx.s.state.game.borrow().game_mode != "Tutorial" {
        d.is_turned_on = true;
        if radio {
            // setInitialPower
            let used = d.use_delta * Tick::new(cx).now as f32;
            d.power_delta = (d.power_delta - used).clamp(0.0, 1.0);
            if d.is_battery_powered && d.power_delta <= 0.0 {
                d.is_turned_on = false;
            }
        }
    }
    Ok(d)
}

/// zombie.iso.objects.IsoWaveSignal.cloneDeviceDataFromItem: the item of each type is made once
fn clone_device_data_from_item(cx: &mut Cx, full: &str) -> Result<Option<DeviceData>, Fail> {
    let templates = &cx.s.state.radio_devices.templates;
    if let Some(d) = templates.borrow().get(full) {
        return Ok(Some(d.clone()));
    }
    let made = super::instance_item::instance_session_item(cx.s, cx.t, full)?;
    let Object::Userdata(item) = made else {
        return Ok(None);
    };
    if !is_radio(&item) {
        return Ok(None);
    }
    let d = item_device(cx, &item)?.snapshot();
    cx.s.state
        .radio_devices
        .templates
        .borrow_mut()
        .insert(full.into(), d.clone());
    Ok(Some(d))
}

/// Runs `f` on the object, on its square or loose.
fn with_object<R>(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&IsoObject) -> R,
) -> Result<R, Fail> {
    if let Some(o) = o.loose.object.borrow().as_deref() {
        return Ok(f(o));
    }
    on(s, o, |_, o, _, _| Ok(f(o)))
}

fn is_television(o: &IsoObject) -> Option<bool> {
    match o.kind {
        ObjectKind::IsoRadio => Some(false),
        ObjectKind::IsoTelevision => Some(true),
        _ => None,
    }
}

/// The IsoWaveSignal of a map object, with its device: the saved one, or that of `init(false)` for one that came from
/// the map. shortcut: a new one goes to the world scene at once, one more picture of the scene each; send a chunk's
/// together if it shows while driving
fn iso_wave(cx: &mut Cx, o: &MapObjectObject) -> Result<Rc<Wave>, Fail> {
    let r = &cx.s.state.radio_devices;
    for list in [&r.devices, &r.loose] {
        if let Some(w) = list.borrow().iter().find(|w| w.is_iso(o)) {
            return Ok(w.clone());
        }
    }
    // Lua may hold the object from before its chunk was read again
    if o.loose.object.borrow().is_none() {
        let now = r.devices.borrow();
        let same = now.iter().find(
            |w| matches!(&w.owner, Owner::Iso(i) if i.at == o.at && i.index.get() == o.index.get()),
        );
        if let Some(w) = same {
            return Ok(w.clone());
        }
    }
    let (tv, saved) = with_object(cx.s, o, |o| {
        let saved = match o.save.as_ref().map(|v| &v.class) {
            Some(ClassSave::WaveSignal(d)) => d.clone(),
            _ => None,
        };
        (is_television(o), saved)
    })?;
    let tv = tv.ok_or_else(npe)?;
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let new = saved.is_none();
    let data = match saved {
        Some(d) => d,
        None => {
            let custom = o.property(cx.s, "CustomItem")?;
            init_device(cx, custom, !tv)?
        }
    };
    let d = DeviceObject::new(data, Parent::Iso(Rc::downgrade(&me)));
    if new {
        d.keep(cx.s)?;
    }
    if tv && !new && o.loose.object.borrow().is_none() {
        // IsoTelevision.load: `overlaySprite = null`
        super::container_follow::set_overlay_sprite(cx.s, o, None)?;
    }
    let w = Rc::new(Wave::new(Owner::Iso(me), tv));
    *w.device.borrow_mut() = Some(d);
    r.loose.borrow_mut().push(w.clone());
    Ok(w)
}

/// zombie.iso.objects.IsoWaveSignal.setDeviceData
fn set_iso_device(
    cx: &mut Cx,
    o: &MapObjectObject,
    data: Option<Rc<DeviceObject>>,
) -> Result<(), Fail> {
    let w = iso_wave(cx, o)?;
    if let Some(old) = w.device() {
        old.clean_sounds_and_emitter(cx.s);
    }
    let d = data.unwrap_or_else(|| DeviceObject::new(DeviceData::new(), Parent::None));
    *d.parent.borrow_mut() = Parent::Iso(o.weak());
    *w.device.borrow_mut() = Some(d.clone());
    d.keep(cx.s)
}

/// zombie.radio.ZomboidRadio.RegisterDevice
fn register_device(state: &State, w: &Rc<Wave>) {
    let r = &state.radio_devices;
    r.loose.borrow_mut().retain(|o| !Rc::ptr_eq(o, w));
    let two_way = w.device().is_some_and(|d| d.data.borrow().two_way);
    let add = |list: &RefCell<Vec<Rc<Wave>>>| {
        let mut list = list.borrow_mut();
        if !list.iter().any(|o| Rc::ptr_eq(o, w)) {
            list.push(w.clone());
        }
    };
    add(&r.devices);
    if two_way {
        add(&r.broadcast);
    }
}

/// zombie.radio.ZomboidRadio.UnRegisterDevice. A device that is no longer two-way leaves `broadcastDevices` too, where
/// the original keeps it for good.
fn un_register_device(state: &State, w: &Rc<Wave>) {
    let r = &state.radio_devices;
    for list in [&r.devices, &r.broadcast] {
        list.borrow_mut().retain(|o| !Rc::ptr_eq(o, w));
    }
}

/// removeFromWorld of an IsoWaveSignal and of a vehicle's radio
fn remove_from_world(state: &State, w: &Rc<Wave>) {
    un_register_device(state, w);
    if let Some(tv) = &w.tv {
        tv.borrow_mut().light = None;
    }
    if let Some(d) = w.device() {
        d.clean(state);
    }
}

/// The device of a chunk that was read again, for the object now in its place: what it plays, its text and its screen
/// are not in the file.
fn go_on(cx: &mut Cx, o: &MapObjectObject, old: &Wave) -> Result<Rc<Wave>, Fail> {
    let me = o.weak().upgrade().ok_or_else(npe)?;
    let w = Wave {
        owner: Owner::Iso(me),
        device: RefCell::new(old.device.take()),
        chat: RefCell::new(old.chat.take()),
        batched: Cell::new(old.batched.get()),
        in_range: Cell::new(old.in_range.get()),
        tv: old.tv.as_ref().map(|tv| RefCell::new(tv.take())),
    };
    if let Some(d) = w.device() {
        *d.parent.borrow_mut() = Parent::Iso(o.weak());
    }
    if let Some(tv) = &w.tv {
        let shown = tv.borrow().shown.clone();
        super::container_follow::set_overlay_sprite(cx.s, o, shown)?;
    }
    Ok(Rc::new(w))
}

/// zombie.iso.objects.IsoWaveSignal.addToWorld of the ones of a chunk that is loaded
pub(super) fn chunk_loaded(
    cx: &mut Cx,
    chunk: (i32, i32),
    found: &[(At, usize)],
) -> Result<(), Fail> {
    let mut old: Vec<Rc<Wave>> = {
        let mut all = cx.s.state.radio_devices.replaced.borrow_mut();
        all.extract_if(.., |w| w.chunk() == Some(chunk)).collect()
    };
    let mut first = Ok(());
    for (at, index) in found {
        let r = object_at(cx.s, *at, Some(*index)).and_then(|o| match o {
            Object::Userdata(u) => {
                let o = map_object(&u)?;
                let tv = with_object(cx.s, o, is_television)?;
                let was = old.iter().position(|w| {
                    matches!(&w.owner, Owner::Iso(i) if i.at == *at) && tv == Some(w.tv.is_some())
                });
                let w = match was {
                    Some(i) => go_on(cx, o, &old.remove(i))?,
                    None => iso_wave(cx, o)?,
                };
                register_device(&cx.s.state, &w);
                Ok(())
            }
            _ => Ok(()),
        });
        first = first.and(r);
    }
    for w in old {
        remove_from_world(&cx.s.state, &w);
    }
    first
}

/// addToWorld of an IsoWaveSignal that Lua puts on a square. shortcut: it is registered with the next `update_all`,
/// which has the Lua thread, less than a frame later
pub(super) fn placed(state: &State, u: &Rc<dyn Userdata>) {
    state.radio_devices.placed.borrow_mut().push(u.clone());
}

/// The devices of a chunk that is read again wait for `chunk_loaded`.
pub(super) fn chunk_replaced(state: &State, chunk: (i32, i32)) {
    let r = &state.radio_devices;
    let all = r.devices.borrow().clone();
    for w in all {
        if w.chunk() == Some(chunk) {
            un_register_device(state, &w);
            r.replaced.borrow_mut().push(w);
        }
    }
}

/// `ZomboidRadio.Reset` and `IsoWaveSignal.Reset`
pub(super) fn reset(state: &State) {
    let r = &state.radio_devices;
    let all = r.devices.borrow().clone();
    for w in all {
        remove_from_world(state, &w);
    }
    for d in r.items.borrow_mut().drain(..) {
        d.clean(state);
    }
    for w in r.replaced.borrow_mut().drain(..) {
        remove_from_world(state, &w);
    }
    r.loose.borrow_mut().clear();
    r.placed.borrow_mut().clear();
    r.broadcast.borrow_mut().clear();
    *r.equiped.borrow_mut() = None;
    *r.caches.borrow_mut() = Default::default();
    r.templates.borrow_mut().clear();
}

// ---- a vehicle's radio ----

/// The WaveSignalDevice of a vehicle's radio. shortcut: it joins `ZomboidRadio.devices` with the first update of the
/// part, not when the vehicle joins the world, so the order of two devices can differ
fn part_wave(state: &State, part: &Rc<VehiclePartObject>) -> Rc<Wave> {
    let found = {
        let all = state.radio_devices.devices.borrow();
        all.iter().find(|w| w.is_part(part)).cloned()
    };
    found.unwrap_or_else(|| {
        let w = Rc::new(Wave::new(Owner::Part(Rc::downgrade(part)), false));
        register_device(state, &w);
        w
    })
}

/// zombie.vehicles.VehiclePart.updateSignalDevice
pub(super) fn update_signal_device(
    cx: &mut Cx,
    part: &Rc<VehiclePartObject>,
    d: &DeviceObject,
) -> Result<(), Fail> {
    let w = part_wave(&cx.s.state, part);
    if d.is_on() && part.is_inventory_item_uninstalled() {
        d.set_is_turned_on(cx, false)?;
    }
    let tick = Tick::new(cx);
    d.update(cx, tick, w.in_range.get())?;
    // playerWithinBounds: its conditions leave only that there is a living player
    let alive = player(cx.s).filter(|p| !super::ingame_time::is_dead(p));
    w.in_range.set(d.is_on() && alive.is_some());
    update_chat(cx.s, &w, d, tick);
    Ok(())
}

/// zombie.vehicles.VehicleParts.removeFromWorld
pub(super) fn vehicle_gone(state: &State, vehicle: &VehicleObject) {
    let all = state.radio_devices.devices.borrow().clone();
    for w in all {
        let gone = match &w.owner {
            Owner::Part(p) => p
                .upgrade()
                .is_none_or(|p| std::ptr::eq(p.vehicle.as_ptr(), vehicle)),
            Owner::Iso(_) => false,
        };
        if gone {
            remove_from_world(state, &w);
        }
    }
}

// ---- text ----

/// zombie.radio.devices.WaveSignalDevice.AddDeviceText(line, r, g, b, guid, codes, distance) of the device's parent
pub(super) fn add_device_text(
    cx: &mut Cx,
    parent: &Parent,
    d: &DeviceObject,
    text: &DeviceText,
) -> Result<(), Fail> {
    match parent {
        Parent::None => Ok(()),
        Parent::Item(item) => item_text(cx, item, d, text),
        Parent::Part(p) => match p.upgrade() {
            Some(p) => {
                let w = part_wave(&cx.s.state, &p);
                wave_text(cx, &w, d, text)
            }
            None => Ok(()),
        },
        Parent::Iso(o) => match o.upgrade() {
            Some(o) => {
                let w = iso_wave(cx, &o)?;
                wave_text(cx, &w, d, text)
            }
            None => Ok(()),
        },
    }
}

fn text_or_nil(s: Option<&str>) -> Object {
    s.map_or(Object::Nil, Object::str)
}

/// `LuaEventManager.triggerEvent("OnDeviceText", guid, codes, x, y, z, line, device)`, not without codes
fn on_device_text(
    cx: &mut Cx,
    text: &DeviceText,
    at: [f32; 3],
    device: Object,
) -> Result<(), Fail> {
    let Some(codes) = text.codes else {
        return Ok(());
    };
    let [x, y, z] = at.map(|v| Object::Number(f64::from(v)));
    let args = [
        text_or_nil(text.guid),
        Object::str(codes),
        x,
        y,
        z,
        Object::str(text.line),
        device,
    ];
    cx.trigger("OnDeviceText", &args)
}

/// AddDeviceText of zombie.iso.objects.IsoWaveSignal and of zombie.vehicles.VehiclePart
fn wave_text(cx: &mut Cx, w: &Rc<Wave>, d: &DeviceObject, text: &DeviceText) -> Result<(), Fail> {
    if !d.is_on() {
        return Ok(());
    }
    if !is_static_sound(Some(text.line)) {
        d.do_receive_signal(cx, text.distance)?;
    }
    let audible = d.data.borrow().device_volume > 0.0;
    if !audible {
        return Ok(());
    }
    add_chat_line(cx, w, text, d.get_device_volume_range() as f32)?;
    let at = w.at().ok_or_else(npe)?;
    on_device_text(cx, text, at, w.object())
}

/// AddDeviceText of zombie.inventory.types.Radio, with IsoGameCharacter.SayRadio
fn item_text(cx: &mut Cx, item: &Item, d: &DeviceObject, text: &DeviceText) -> Result<(), Fail> {
    if !is_static_sound(Some(text.line)) {
        d.do_receive_signal(cx, text.distance)?;
    }
    let Some(p) = player_of_item(item)? else {
        return Ok(());
    };
    let audible = d.data.borrow().device_volume > 0.0;
    if !audible || has_trait(&p, &["deaf"]) {
        return Ok(());
    }
    say_over_player(cx.s, text, "radio");
    on_device_text(cx, text, [-1.0; 3], Object::Userdata(item.clone()))
}

/// The default AddDeviceText(player, ...) of zombie.radio.devices.WaveSignalDevice for the equipped radio
fn equiped_text(
    cx: &mut Cx,
    p: &Rc<IsoPlayerObject>,
    item: &Item,
    d: &DeviceObject,
    text: &DeviceText,
) -> Result<(), Fail> {
    let audible = d.data.borrow().device_volume > 0.0;
    if !audible {
        return Ok(());
    }
    if !is_static_sound(Some(text.line)) {
        d.do_receive_signal(cx, text.distance)?;
    }
    if has_trait(p, &["deaf"]) {
        return Ok(());
    }
    // getEquipWornOrHotbarParent() == player: what radioEquipedCheck found is in a hand, on the back or in the hotbar
    say_over_player(cx.s, text, "default");
    on_device_text(cx, text, [-1.0; 3], Object::Userdata(item.clone()))
}

/// `player.getChatElement().addChatLine(line, r, g, b, UIFont.Medium, range, tag, true, true, true, false, false, true)`:
/// they hear their own radio whole
fn say_over_player(s: &Js, text: &DeviceText, tag: &str) {
    let set = LineSettings {
        bbcode: true,
        images: true,
        icons: true,
        colors: false,
        fonts: false,
        equalize_heights: true,
    };
    with_overhead(s, |o, tm, texture| {
        chat(o, tm, &mut *texture).add_chat_line(
            text.line,
            text.rgb,
            UIFont::Medium,
            tag,
            set,
            tm,
            texture,
        );
    });
}

/// Where someone or something is, for ChatElement.getScrambleValue
fn hearing(s: &JavaStatics, at: [f32; 3]) -> Result<Hearing, Fail> {
    let [x, y, z] = at.map(fastfloor);
    let square = with_tables(s, |g, _| Ok(g.get_grid_square(x, y, z).map(room_index)))?;
    let room = square.flatten();
    Ok(Hearing {
        at,
        has_square: square.is_some(),
        building: room.map(|r| with_room(s, r, |r| r.building)).transpose()?,
        room,
    })
}

/// zombie.chat.ChatElement.addChatLine of a device: how the player hears it
fn add_chat_line(
    cx: &mut Cx,
    w: &Rc<Wave>,
    text: &DeviceText,
    base_range: f32,
) -> Result<(), Fail> {
    let s = cx.s;
    let Some(p) = player(s) else {
        return Ok(());
    };
    if has_trait(&p, &["deaf"]) && !is_facing(s, w, &p)? {
        return Ok(());
    }
    let owner = hearing(s, w.at().ok_or_else(npe)?)?;
    let scramble = get_scramble_value(&owner, &hearing(s, position(&p))?, base_range);
    let heard = scramble < 1.0;
    if !heard {
        return Ok(());
    }
    let scrambled = if scramble > 0.0 {
        let intensity = (100.0 * scramble) as i32;
        Some(cx.rand(|r| {
            let radio = &mut s.state.radio.borrow_mut().radio;
            radio.scramble_string(text.line, intensity, true, Some("..."), r)
        })?)
    } else {
        None
    };
    let set = LineSettings {
        bbcode: true,
        images: true,
        icons: true,
        colors: true,
        fonts: true,
        equalize_heights: true,
    };
    with_overhead(s, |_, tm, texture| {
        let mut chat = w.chat.borrow_mut();
        let chat = chat.get_or_insert_with(|| {
            let mut c = ChatElement::new(5, tm, &mut *texture);
            // what updateHistory made of the one that said nothing yet
            c.history_val = 0.0;
            c
        });
        chat.add_heard_line(
            text.line,
            scrambled.as_deref(),
            text.rgb,
            UIFont::Medium,
            "default",
            set,
            tm,
            texture,
        );
    });
    Ok(())
}

/// `chatElement.setHistoryRange(range * 0.6F); chatElement.update()`
fn update_chat(s: &JavaStatics, w: &Wave, d: &DeviceObject, tick: Tick) {
    if let Some(c) = &mut *w.chat.borrow_mut() {
        let range = d.get_device_volume_range() as f32 * 0.6;
        let near = w
            .at()
            .zip(player(s))
            .map(|(at, p)| player_within_bounds(at, position(&p), range));
        c.update_device(tick.multiplier, near);
    }
}

// ---- transmissions ----

/// zombie.radio.ZomboidRadio.update in single player
pub(super) fn update(cx: &mut Cx) -> Result<(), Fail> {
    let s = cx.s;
    // LouisvilleObfuscationCheck
    let north = player(s).is_some_and(|p| position(&p)[1] < 3550.0);
    let interference = super::exposed_game_time::with_climate(s, |c| {
        let w = &c.weather_period;
        weather_interference(
            w.is_running,
            w.current_strength,
            w.is_thunder_storm,
            w.is_tropical_storm,
            w.is_blizzard,
        )
    })
    .map_err(|e| not_ported(&e))?;
    let channels = {
        let radio = &mut s.state.radio.borrow_mut().radio;
        if north {
            radio.louisville_obfuscation = true;
        }
        radio.weather_interference = interference;
        radio.begin_update();
        radio.channel_count()
    };
    let multiplier = cx.multiplier();
    let mut first = Ok(());
    for i in 0..channels {
        let sent = cx.rand(|r| {
            let radio = &mut s.state.radio.borrow_mut().radio;
            radio.update_channel(i, multiplier, r)
        })?;
        if let Some(t) = sent {
            let signal = Signal {
                source: (0, 0),
                channel: t.frequency,
                msg: t.text,
                guid: None,
                codes: Some(t.effects),
                rgb: [t.r, t.g, t.b],
                strength: -1,
                is_tv: t.is_tv,
            };
            first = first.and(send_transmission(cx, signal));
        }
    }
    first.and(player_speech(cx))
}

/// The end of zombie.radio.ZomboidRadio.update: what the player said since the last look goes out on the two-way radio
/// they hold and on those around them.
fn player_speech(cx: &mut Cx) -> Result<(), Fail> {
    let s = cx.s;
    let Some(p) = player(s) else {
        return Ok(());
    };
    let line = {
        let said = s.state.overhead.borrow();
        let Some(line) = &said.last_spoken_line else {
            return Ok(());
        };
        let radio = &mut s.state.radio.borrow_mut().radio;
        if radio.player_last_line.as_ref() == Some(line) {
            return Ok(());
        }
        radio.player_last_line = Some(line.clone());
        line.clone()
    };
    let here = {
        let [x, y, _] = position(&p).map(fastfloor);
        (x, y)
    };
    // freqlist: the channel, the source and the transmit range
    let mut list: Vec<(i32, (i32, i32), i32)> = Vec::new();
    let mut add = |d: &DeviceData, at: (i32, i32)| {
        match list.iter_mut().find(|(c, ..)| *c == d.channel) {
            None => list.push((d.channel, at, d.transmit_range)),
            Some(e) if e.2 < d.transmit_range => *e = (d.channel, at, d.transmit_range),
            Some(_) => {}
        };
    };
    // checkPlayerForDevice
    if let Some(d) = equiped_device(cx)? {
        let d = d.data.borrow();
        if d.is_portable && d.two_way && d.is_turned_on && !d.mic_is_muted {
            add(&d, here);
        }
    }
    let broadcast = s.state.radio_devices.broadcast.borrow().clone();
    for w in broadcast {
        let (Some(d), Some([x, y, _])) = (w.device(), w.at()) else {
            continue;
        };
        let d = d.data.borrow();
        let at = (fastfloor(x), fastfloor(y));
        if d.is_turned_on
            && d.two_way
            && w.in_range.get()
            && !d.mic_is_muted
            && ZomboidRadio::get_distance(here, at) < d.mic_range
        {
            add(&d, at);
        }
    }
    if list.is_empty() {
        return Ok(());
    }
    // the order of java.util.HashMap.entrySet
    let len = list.len();
    list.sort_by_key(|(c, ..)| java_bucket(*c, len));
    let c = super::exposed_core::mp_text_color(s)?;
    let rgb = [c.r.get(), c.g.get(), c.b.get()];
    for (channel, source, strength) in list {
        let signal = Signal {
            source,
            channel,
            msg: line.clone(),
            guid: None,
            codes: None,
            rgb,
            strength,
            is_tv: false,
        };
        send_transmission(cx, signal)?;
    }
    Ok(())
}

/// zombie.radio.ZomboidRadio.SendTransmission in single player
fn send_transmission(cx: &mut Cx, mut t: Signal) -> Result<(), Fail> {
    let s = cx.s;
    let interfered = cx.rand(|r| {
        let radio = &mut s.state.radio.borrow_mut().radio;
        radio.interfere(&mut t.msg, t.strength, t.is_tv, r)
    })?;
    if interfered {
        t.rgb = [0.5; 3];
        t.codes = Some(String::new());
    }
    distribute_transmission(cx, t)
}

/// zombie.radio.ZomboidRadio.doDeviceRangeDistortion with the reset of its flag before
fn range_distortion(cx: &mut Cx, msg: &str, strength: i32, dist: i32) -> Result<String, Fail> {
    let s = cx.s;
    cx.rand(|r| {
        let radio = &mut s.state.radio.borrow_mut().radio;
        radio.has_applied_range_distortion = false;
        radio.do_device_range_distortion(msg, strength, dist, r)
    })
}

/// `hasAppliedRangeDistortion`: what the last distortion left, also for a signal without a strength
fn distorted(s: &JavaStatics) -> bool {
    s.state.radio.borrow().radio.has_applied_range_distortion
}

/// zombie.radio.ZomboidRadio.DistributeTransmission in single player
fn distribute_transmission(cx: &mut Cx, mut t: Signal) -> Result<(), Fail> {
    if !t.is_tv {
        distribute_to_player(cx, &t)?;
    }
    let devices = cx.s.state.radio_devices.devices.borrow().clone();
    for w in devices {
        let Some(d) = w.device() else {
            continue;
        };
        let (on, tv, channel, no_transmit) = {
            let d = d.data.borrow();
            (d.is_turned_on, d.is_television, d.channel, d.no_transmit)
        };
        if !on || tv != t.is_tv {
            continue;
        }
        // the devices after one that plays a tape get nothing, as in the original
        if d.is_playing_media() || no_transmit {
            return Ok(());
        }
        let Some([x, y, _]) = w.at().filter(|_| t.channel == channel) else {
            continue;
        };
        let at = (fastfloor(x), fastfloor(y));
        if t.strength != -1 && !(t.source.0 != at.0 && t.source.1 != at.1) {
            continue;
        }
        let mut distance = -1;
        if t.strength > 0 {
            distance = ZomboidRadio::get_distance(at, t.source);
            t.msg = range_distortion(cx, &t.msg, t.strength, distance)?;
        }
        let text = DeviceText {
            line: &t.msg,
            rgb: if distorted(cx.s) { [0.5; 3] } else { t.rgb },
            guid: t.guid.as_deref(),
            codes: t.codes.as_deref(),
            distance,
        };
        let parent = d.parent.borrow().clone();
        add_device_text(cx, &parent, &d, &text)?;
    }
    Ok(())
}

/// zombie.radio.ZomboidRadio.DistributeToPlayer and DistributeToPlayerInternal
fn distribute_to_player(cx: &mut Cx, t: &Signal) -> Result<(), Fail> {
    let Some(p) = player(cx.s) else {
        return Ok(());
    };
    let Some(d) = equiped_device(cx)? else {
        return Ok(());
    };
    {
        let v = d.data.borrow();
        if !v.is_portable
            || !v.is_turned_on
            || v.channel != t.channel
            || v.device_volume <= 0.0
            || v.no_transmit
            || d.is_playing_media()
        {
            return Ok(());
        }
    }
    let mut distance = -1;
    if t.strength >= 0 {
        let [x, y, _] = position(&p);
        distance = ZomboidRadio::get_distance((x as i32, y as i32), t.source);
        if !(distance > 3 && distance < t.strength) {
            return Ok(());
        }
    }
    let msg = if t.strength > 0 {
        range_distortion(cx, &t.msg, t.strength, distance)?
    } else {
        t.msg.clone()
    };
    let distorted = distorted(cx.s);
    let text = DeviceText {
        line: &msg,
        rgb: if distorted { [0.5; 3] } else { t.rgb },
        guid: t.guid.as_deref(),
        codes: t.codes.as_deref(),
        distance,
    };
    let Parent::Item(item) = d.parent.borrow().clone() else {
        return Ok(());
    };
    if distorted {
        item_text(cx, &item, &d, &text)
    } else {
        equiped_text(cx, &p, &item, &d, &text)
    }
}

/// The devices' part of zombie.radio.ZomboidRadio.UpdateScripts, every ten minutes: the player listens to those near.
pub(super) fn players_listen(s: &Js) {
    let devices = s.state.radio_devices.devices.borrow().clone();
    for w in devices {
        if let Some(d) = w.device().filter(|_| w.in_range.get()) {
            d.trigger_player_listening(s);
        }
    }
}

// ---- the frame ----

/// IsoGameCharacter.radioEquipedCheck, then `update` of the items in use and of the loaded IsoWaveSignals. The
/// vehicles' radios update with their parts.
pub(super) fn update_all(cx: &mut Cx) -> Result<(), Fail> {
    let mut first = match player(cx.s) {
        Some(p) => radio_equiped_check(cx, &p),
        None => Ok(()),
    };
    let tick = Tick::new(cx);
    first = first.and(update_items(cx, tick));
    let r = &cx.s.state.radio_devices;
    let placed = std::mem::take(&mut *r.placed.borrow_mut());
    for u in placed {
        // gone already: with_object fails and it stays out
        if let Ok(w) = map_object(&u).and_then(|o| iso_wave(cx, o)) {
            register_device(&cx.s.state, &w);
        }
    }
    // one that only this list holds went with the Lua that made it
    r.loose.borrow_mut().retain(|w| match &w.owner {
        Owner::Iso(o) => Rc::strong_count(o) > 1,
        Owner::Part(_) => false,
    });
    let devices = r.devices.borrow().clone();
    for w in devices {
        let Owner::Iso(o) = &w.owner else {
            continue;
        };
        let on_square = o.loose.object.borrow().is_none()
            && with_object(cx.s, o, is_television).is_ok_and(|tv| tv.is_some());
        if !on_square {
            // taken away by Lua
            remove_from_world(&cx.s.state, &w);
            continue;
        }
        first = first.and(update_iso(cx, &w, o, tick));
    }
    first
}

/// zombie.iso.objects.IsoWaveSignal.update and IsoTelevision.update
fn update_iso(cx: &mut Cx, w: &Wave, o: &MapObjectObject, tick: Tick) -> Result<(), Fail> {
    let d = w.device().ok_or_else(npe)?;
    d.update(cx, tick, w.in_range.get())?;
    let on = d.is_on();
    // playerWithinBounds: its conditions leave only that there is a player
    w.in_range.set(on && player(cx.s).is_some());
    if let Some(tv) = &w.tv {
        let tv = &mut *tv.borrow_mut();
        if on {
            update_light_source(cx, tv, o.at, w.has_chat(), tick)?;
        } else {
            tv.light = None;
        }
    }
    update_chat(cx.s, w, &d, tick);
    if let Some(tv) = &w.tv {
        update_television(cx.s, &mut tv.borrow_mut(), o, &d)?;
    }
    Ok(())
}

/// zombie.iso.objects.IsoTelevision.updateLightSource
fn update_light_source(
    cx: &mut Cx,
    tv: &mut Television,
    (x, y, z): At,
    chat: bool,
    tick: Tick,
) -> Result<(), Fail> {
    /// `IsoWaveSignal.lightSourceRadius`
    const RADIUS: i32 = 4;
    tv.tick_is_light_update = false;
    let light = tv.light.get_or_insert(Lamp {
        x,
        y,
        z,
        rgb: [0.0, 0.0, 1.0],
        radius: RADIUS,
        active: true,
    });
    tv.light_update_cnt += tick.multiplier;
    if tv.light_update_cnt >= tv.next_light_update {
        let (base, interval) = if chat {
            (0.0, cx.rand(|r| r.next_float(15.0, 300.0))?)
        } else {
            (0.6, cx.rand(|r| r.next_float(200.0, 400.0))?)
        };
        let intensity = cx.rand(|r| r.next_float(base, 1.0))?;
        tv.tick_is_light_update = true;
        let gb = cx.rand(|r| r.next_float(0.65, 0.85))?;
        light.rgb = [0.58 + 0.25 * intensity, gb, gb];
        light.radius = 1 + ((RADIUS - 1) as f32 * intensity) as i32;
        tv.light_update_cnt = 0.0;
        tv.next_light_update = interval;
    }
    Ok(())
}

/// zombie.iso.objects.IsoTelevision.update after `super.update()`: setupDefaultScreens and updateTvScreen
fn update_television(
    s: &Js,
    tv: &mut Television,
    o: &MapObjectObject,
    d: &DeviceObject,
) -> Result<(), Fail> {
    let sprite = with_object(s, o, |o| o.sprite)?;
    if tv.cached.is_some() && tv.cached != sprite {
        tv.has_setup_screens = false;
        tv.screens.clear();
        tv.current = Screen::Off;
        tv.next_light_update = 0.0;
    }
    if !tv.has_setup_screens {
        setup_default_screens(s, tv, sprite)?;
    }
    let screen = if d.is_on() && !tv.screens.is_empty() {
        if !d.is_receiving_signal() && !d.is_playing_media() {
            Screen::Test
        } else if tv.tick_is_light_update || tv.current != Screen::Alternate {
            Screen::Alternate
        } else {
            return Ok(());
        }
    } else {
        Screen::Off
    };
    // setScreen
    if screen == tv.current && screen != Screen::Alternate {
        return Ok(());
    }
    tv.current = screen;
    let name = next_screen(screen, tv.screens.len(), &mut tv.sprite_index);
    let name = name.map(|i| tv.screens[i].clone());
    tv.shown.clone_from(&name);
    super::container_follow::set_overlay_sprite(s, o, name)
}

/// The picture zombie.iso.objects.IsoTelevision.setScreen chooses among `len` ones
fn next_screen(screen: Screen, len: usize, sprite_index: &mut usize) -> Option<usize> {
    match screen {
        Screen::Off => None,
        Screen::Test => (len > 0).then_some(0),
        Screen::Alternate if len < 2 => None,
        Screen::Alternate if len == 2 => Some(1),
        Screen::Alternate => {
            *sprite_index += 1;
            if *sprite_index > len - 1 {
                *sprite_index = 1;
            }
            Some(*sprite_index)
        }
    }
}

/// zombie.iso.objects.IsoTelevision.setupDefaultScreens
fn setup_default_screens(
    s: &Js,
    tv: &mut Television,
    sprite: Option<SpriteRef>,
) -> Result<(), Fail> {
    tv.has_setup_screens = true;
    tv.cached = sprite;
    let sprite = sprite.ok_or_else(npe)?;
    with_sprites(s, |t| {
        if tv.screens.is_empty() {
            for offset in [16, 32, 48, 64] {
                let found = get_sprite_offset(&t.sprites, sprite, offset);
                if let Some(r) = found.map_err(|e| not_ported(&e))? {
                    tv.screens.extend(t.sprites.sprite(r).name.clone());
                }
            }
        }
        let facing = &t.sprites.sprite(sprite).properties;
        tv.facing = match facing.get(&t.alias, pt::FACING) {
            Some("N") => Some(D::N),
            Some("S") => Some(D::S),
            Some("W") => Some(D::W),
            Some("E") => Some(D::E),
            _ => None,
        };
        Ok(())
    })
}

/// zombie.iso.objects.IsoTelevision.isFacing(player), false for a radio: the television and the player face each other
fn is_facing(s: &JavaStatics, w: &Wave, p: &IsoPlayerObject) -> Result<bool, Fail> {
    let (Some(tv), Owner::Iso(o)) = (&w.tv, &w.owner) else {
        return Ok(false);
    };
    let (x, y, z) = o.at;
    let seen = {
        let vis = s.state.square_vis.borrow();
        vis.as_ref().is_some_and(|f| f(x, y, z) & 2 != 0)
    };
    let Some(facing) = tv.borrow().facing.filter(|_| seen) else {
        return Ok(false);
    };
    let [px, py, _] = position(p);
    let dir = match p.walk.forward.get() {
        Some((x, y)) => D::from_angle_xy(x, y),
        None => D::from_index(p.player.borrow().character.moving.dir),
    };
    Ok(faces(facing, (x, y), (px, py), dir))
}

/// ... for a television at `sq` that faces `facing`
fn faces(facing: D, sq: (i32, i32), (x, y): (f32, f32), dir: D) -> bool {
    let (front, dirs) = match facing {
        D::N => (y < sq.1 as f32, [D::SW, D::S, D::SE]),
        D::S => (y >= (sq.1 + 1) as f32, [D::NW, D::N, D::NE]),
        D::W => (x < sq.0 as f32, [D::SE, D::E, D::NE]),
        D::E => (x >= (sq.0 + 1) as f32, [D::SW, D::W, D::NW]),
        _ => return false,
    };
    front && dirs.contains(&dir)
}

/// The `lightSource` of the televisions that are on
pub(super) fn lamps(state: &State) -> Vec<Lamp> {
    let all = state.radio_devices.devices.borrow();
    all.iter()
        .filter_map(|w| w.tv.as_ref()?.borrow().light)
        .collect()
}

/// The lines of a radio over the player's head are not shown: they carry one that is off (IsoGameCharacter.renderlast)
pub(super) fn ignore_radio_lines(s: &JavaStatics) -> bool {
    let equiped = s.state.radio_devices.equiped.borrow().clone();
    equiped
        .and_then(|e| live_item(s, &e))
        .is_some_and(|d| !d.is_on())
}

/// zombie.iso.objects.IsoWaveSignal.renderlast and the radios' part of zombie.vehicles.BaseVehicle.renderlast, with the
/// camera's getOffX, getOffY and zoom
pub(super) fn render_last(s: &JavaStatics, [off_x, off_y, zoom]: [f32; 3]) {
    let devices = s.state.radio_devices.devices.borrow().clone();
    for w in devices {
        w.batched.set(false);
        let mut chat = w.chat.borrow_mut();
        let Some(c) = chat.as_mut().filter(|c| c.has_chat_to_display) else {
            continue;
        };
        let (Some(d), Some([x, y, z])) = (w.device(), w.at()) else {
            continue;
        };
        let deaf = || player(s).is_some_and(|p| has_trait(&p, &["deaf"]));
        let (clear, down) = match &w.owner {
            Owner::Part(_) => (!d.is_on(), 40.0),
            Owner::Iso(o) => {
                let seen = || {
                    let vis = s.state.square_vis.borrow();
                    vis.as_ref()
                        .is_some_and(|f| f(o.at.0, o.at.1, o.at.2) & 1 != 0)
                };
                let unheard = deaf() && (w.tv.is_none() || !seen());
                (!d.is_on() || unheard, 100.0)
            }
        };
        if clear {
            c.clear();
            continue;
        }
        // offsetX 64 and offsetY 192 at the tiles' double size
        let sx = (x_to_screen(x, y, 2) - off_x - 64.0 + 64.0) / zoom;
        let sy = (y_to_screen(x, y, z, 0, 2) - off_y - 192.0 + down) / zoom;
        w.batched.set(c.render_batched(sx as i32, sy as i32, false));
    }
}

/// The devices' part of zombie.chat.ChatElement.RenderBatch(0)
pub(super) fn render_batch(
    s: &JavaStatics,
    sr: &mut SpriteRenderer,
    screen: (i32, i32),
    backdrop: Option<&crate::zombie::chat::nine_grid_texture::NineGridTexture>,
) {
    for w in s.state.radio_devices.devices.borrow().iter() {
        if w.batched.take() {
            if let Some(c) = &mut *w.chat.borrow_mut() {
                c.render(sr, screen, backdrop);
            }
        }
    }
}

// ---- recorded media in items ----

/// `getMediaType()` of the item with that `recordedMediaIndex`: its medium's, -1 without one
pub(super) fn media_type(s: &JavaStatics, index: i16) -> i8 {
    let r = s.state.radio.borrow();
    let at = r.media.get_media_data_from_index(index);
    at.and_then(|at| r.media.media.get(at))
        .map_or(-1, |m| m.get_media_type())
}

/// zombie.inventory.InventoryItem.setRecordedMediaIndex
pub(super) fn set_recorded_media_index(s: &Js, item: &Item, index: i16) -> Result<(), Fail> {
    let medium = {
        let r = s.state.radio.borrow();
        let at = r.media.get_media_data_from_index(index);
        at.and_then(|at| r.media.media.get(at))
            .map(|m| (m.id.clone(), m.item_display_name.clone()))
    };
    // getTranslatedItemDisplayName
    let name = match medium.as_ref().and_then(|(_, n)| n.as_deref()) {
        Some(key) => Some(super::exposed_methods::translator_get_text(s, key, &[])?),
        None => None,
    };
    super::exposed_inventory_item::write_item(&item_of(item)?.place(), |i| {
        match medium {
            Some((id, _)) => {
                i.recorded_media_index = index;
                i.recorded_media_id = Some(id);
                i.name = name;
            }
            None => {
                i.recorded_media_index = -1;
                i.recorded_media_id = None;
                // an index of no medium keeps the name; none at all gives back the script's
                if index < 0 {
                    i.name = None;
                }
            }
        }
    })
}

// ---- Lua ----

fn item_arg(cf: &FrameRef) -> Result<Item, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => {
            item_of(&u)?;
            Ok(u)
        }
        _ => Err(npe()),
    }
}

/// The WaveSignalDevice argument of RegisterDevice (None: null, or an item, which is never registered)
fn wave_arg(cx: &mut Cx, cf: &FrameRef, i: i32) -> Result<Option<Rc<Wave>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            if let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() {
                return iso_wave(cx, o).map(Some);
            }
            if let Some(p) = u.as_any().downcast_ref::<VehiclePartObject>() {
                let p = p.me.upgrade().ok_or_else(npe)?;
                return Ok(Some(part_wave(&cx.s.state, &p)));
            }
            Err(type_error("WaveSignalDevice", &Object::Userdata(u)))
        }
        o => Err(type_error("WaveSignalDevice", &o)),
    }
}

/// (sourceX, sourceY, channel, msg, guid, codes, r, g, b, signalStrength, isTV)
fn signal_args(cf: &FrameRef, first: i32) -> Result<Signal, Fail> {
    let at = |i| first + i;
    Ok(Signal {
        source: (int_arg(cf, at(0))?, int_arg(cf, at(1))?),
        channel: int_arg(cf, at(2))?,
        msg: string_arg(cf, at(3))?.ok_or_else(npe)?,
        guid: string_arg(cf, at(4))?,
        codes: string_arg(cf, at(5))?,
        rgb: [
            float_arg(cf, at(6))?,
            float_arg(cf, at(7))?,
            float_arg(cf, at(8))?,
        ],
        strength: int_arg(cf, at(9))?,
        is_tv: super::exposed_methods::bool_arg(cf, at(10))?,
    })
}

fn device_list(cf: &FrameRef, list: &RefCell<Vec<Rc<Wave>>>) -> super::exposer::Ret {
    // shortcut: a copy of the list, so what Lua adds to it is lost
    let all = list.borrow().iter().map(|w| w.object()).collect();
    ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(all)))))
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.radio.ZomboidRadio", "getDevices") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            device_list(cf, &s.state.radio_devices.devices)
        },
        ("zombie.radio.ZomboidRadio", "getBroadcastDevices") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            device_list(cf, &s.state.radio_devices.broadcast)
        },
        ("zombie.radio.ZomboidRadio", "RegisterDevice") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            if let Some(w) = wave_arg(&mut Cx { s, t }, cf, 1)? {
                register_device(&s.state, &w);
            }
            Ok(0)
        },
        ("zombie.radio.ZomboidRadio", "UnRegisterDevice") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            if let Some(w) = wave_arg(&mut Cx { s, t }, cf, 1)? {
                un_register_device(&s.state, &w);
            }
            Ok(0)
        },
        // with `long source` first: 12 arguments. NOT PORTED: that of a ChatMessage
        ("zombie.radio.ZomboidRadio", "SendTransmission") => |s, t, cf, n| {
            let first = if n == 13 { 2 } else { 1 };
            if n != 13 {
                want_args(n, true, 11)?;
            }
            send_transmission(&mut Cx { s, t }, signal_args(cf, first)?)?;
            Ok(0)
        },
        ("zombie.radio.ZomboidRadio", "DistributeTransmission") => |s, t, cf, n| {
            want_args(n, true, 11)?;
            distribute_transmission(&mut Cx { s, t }, signal_args(cf, 1)?)?;
            Ok(0)
        },
        ("zombie.characters.IsoPlayer", "getEquipedRadio") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = s.state.radio_devices.equiped.borrow().clone();
            ret(cf, item.map_or(Object::Nil, Object::Userdata))
        },
        ("zombie.inventory.types.Radio", "getDeviceData") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(item_device(&mut Cx { s, t }, &item_arg(cf)?)?))
        },
        ("zombie.inventory.types.Radio", "setDeviceData") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let data = super::vehicles::device::device_arg(cf, 1)?;
            set_item_device(&mut Cx { s, t }, &item_arg(cf)?, data)?;
            Ok(0)
        },
        (
            "zombie.iso.objects.IsoRadio" | "zombie.iso.objects.IsoTelevision",
            "getDeviceData" | "setDeviceData" | "HasPlayerInRange" | "hasChatToDisplay" | "Say"
            | "isFacing",
        ) => return iso_method(name),
        (c, _) if c.starts_with("zombie.inventory.") => return media_method(name),
        _ => return None,
    })
}

/// The methods of an IsoRadio or IsoTelevision about its device
pub(super) fn iso_method(name: &str) -> Option<Imp> {
    macro_rules! wave {
        ($args:literal, |$cx:ident, $cf:ident, $o:ident, $w:ident| $e:expr) => {
            |s, t, $cf, n| {
                want_args(n, true, $args)?;
                let u = super::exposed_doors::receiver($cf)?;
                let $o = map_object(&u)?;
                let $cx = &mut Cx { s, t };
                let $w = iso_wave($cx, $o)?;
                $e
            }
        };
    }
    Some(match name {
        "getDeviceData" => wave!(0, |_cx, cf, _o, w| {
            ret(cf, w.device().map_or(Object::Nil, ud))
        }),
        "setDeviceData" => wave!(1, |cx, cf, o, _w| {
            let data = super::vehicles::device::device_arg(cf, 1)?;
            set_iso_device(cx, o, data)?;
            Ok(0)
        }),
        "HasPlayerInRange" => wave!(0, |_cx, cf, _o, w| ret_bool(cf, w.in_range.get())),
        "hasChatToDisplay" => wave!(0, |_cx, cf, _o, w| ret_bool(cf, w.has_chat())),
        "Say" => wave!(1, |cx, cf, _o, w| {
            let line = string_arg(cf, 1)?.ok_or_else(npe)?;
            let d = w.device().ok_or_else(npe)?;
            wave_text(cx, &w, &d, &DeviceText::plain(&line, [1.0; 3], -1))?;
            Ok(0)
        }),
        "isFacing" => wave!(1, |cx, cf, _o, w| {
            let Object::Userdata(p) = cf.get(1) else {
                return ret_bool(cf, false);
            };
            let p = p.as_any().downcast_ref::<IsoPlayerObject>();
            let b = p.map(|p| is_facing(cx.s, &w, p)).transpose()?;
            ret_bool(cf, b.unwrap_or(false))
        }),
        _ => return None,
    })
}

/// The recorded medium of zombie.inventory.InventoryItem. NOT PORTED: setMediaType (`mediaType` is the medium's).
fn media_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isRecordedMedia" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = read_item(&item_arg(cf)?, |i| Ok(i.recorded_media_index >= 0))?;
            ret_bool(cf, b)
        },
        "getMediaType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let index = read_item(&item_arg(cf)?, |i| Ok(i.recorded_media_index))?;
            ret_int(cf, i32::from(media_type(s, index)))
        },
        "getRecordedMediaIndex" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let index = read_item(&item_arg(cf)?, |i| Ok(i.recorded_media_index))?;
            ret_int(cf, i32::from(index))
        },
        "setRecordedMediaIndex" | "setRecordedMediaIndexInteger" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            set_recorded_media_index(s, &item_arg(cf)?, int_arg(cf, 1)? as i16)?;
            Ok(0)
        },
        "setRecordedMediaData" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(at) = super::exposed_radio::media_arg(cf, 1)? {
                let index = s.state.radio.borrow().media.get_index_for_media_data(at);
                if index >= 0 {
                    set_recorded_media_index(s, &item_arg(cf)?, index)?;
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IsoTelevision.setScreen: the test picture, then the others in turn without it
    #[test]
    fn a_television_goes_through_its_pictures() {
        let mut index = 0;
        let mut next = |screen, len| next_screen(screen, len, &mut index);
        assert_eq!(next(Screen::Test, 4), Some(0));
        let shown: Vec<_> = (0..5).map(|_| next(Screen::Alternate, 4)).collect();
        assert_eq!(shown, [1, 2, 3, 1, 2].map(Some));
        assert_eq!(next(Screen::Alternate, 2), Some(1));
        assert_eq!(next(Screen::Alternate, 1), None);
        assert_eq!(next(Screen::Off, 4), None);
    }

    #[test]
    fn a_deaf_player_reads_a_television_from_its_front() {
        let sq = (10, 10);
        assert!(faces(D::S, sq, (10.5, 12.0), D::N));
        assert!(!faces(D::S, sq, (10.5, 12.0), D::S), "looks away");
        assert!(!faces(D::S, sq, (10.5, 9.0), D::N), "behind it");
        assert!(faces(D::W, sq, (9.5, 10.5), D::NE));
        assert!(faces(D::E, sq, (11.0, 10.5), D::W));
        assert!(faces(D::N, sq, (10.5, 9.9), D::SE));
    }
}
