//! zombie.radio as the Lua reaches it: ZomboidRadio, RadioScriptManager and its channels, the broadcasts and lines the
//! Lua makes, and RecordedMedia with its MediaData; and `ZomboidRadio.Init` on the session. Same conventions as
//! `exposed_methods`; the devices are in `radio_devices`. NOT PORTED: RadioScript and RadioData as Lua objects.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::exposed_boot::ColorObject;
use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_opt, ret_str,
    string_arg, string_arg_nn, translator_get_text, type_error, ud, want_args, with_this,
    ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use super::world_init_host::Session;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::vm::coroutine::FrameRef as Frame;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::translator::Translator;
use crate::zombie::game_states::game_loading_state::GameLoadingHost;
use crate::zombie::radio::channel_category::{ChannelCategory, GameMode};
use crate::zombie::radio::media::media_data::{MediaData, MediaLineData};
use crate::zombie::radio::media::recorded_media::MediaLibrary;
use crate::zombie::radio::radio_data::RadioText;
use crate::zombie::radio::scripting::radio_broad_cast::{BroadcastId, RadioBroadCast};
use crate::zombie::radio::scripting::radio_channel::RadioChannel;
use crate::zombie::radio::scripting::radio_line::RadioLine;
use crate::zombie::radio::scripting::radio_script_manager::RadioScriptManager;
use crate::zombie::radio::zomboid_radio::{is_static_sound, InitInputs, ZomboidRadio};

const RADIO: &str = "zombie.radio.ZomboidRadio";
const SCRIPT_MANAGER: &str = "zombie.radio.scripting.RadioScriptManager";
const CHANNEL: &str = "zombie.radio.scripting.RadioChannel";
const DYNAMIC_CHANNEL: &str = "zombie.radio.scripting.DynamicRadioChannel";
const BROADCAST: &str = "zombie.radio.scripting.RadioBroadCast";
const LINE: &str = "zombie.radio.scripting.RadioLine";
const RECORDED_MEDIA: &str = "zombie.radio.media.RecordedMedia";
const MEDIA_DATA: &str = "zombie.radio.media.MediaData";
const MEDIA_LINE: &str = "zombie.radio.media.MediaData$MediaLineData";
const CATEGORY: &str = "zombie.radio.ChannelCategory";

/// `ZomboidRadio.instance` with its static RecordedMedia, and the Lua object of each channel, broadcast and medium.
pub struct RadioState {
    pub radio: ZomboidRadio,
    pub media: MediaLibrary,
    /// RecordedMedia.disableLineLearning
    pub disable_line_learning: bool,
    /// The `recorded_media.bin` `RecordedMedia.init` wrote, for the host that writes the save's files
    pub media_file: Option<Vec<u8>>,
    channels: HashMap<i32, Rc<ChannelObject>>,
    broadcasts: HashMap<BroadcastId, Rc<BroadcastObject>>,
    media_objects: HashMap<usize, Rc<MediaObject>>,
}

impl Default for RadioState {
    /// zombie.radio.ZomboidRadio.<init> (`lastRecordedHour` is written again by Init)
    fn default() -> Self {
        RadioState {
            radio: ZomboidRadio::new(GameMode::SinglePlayer, 0),
            media: MediaLibrary::default(),
            disable_line_learning: false,
            media_file: None,
            channels: HashMap::new(),
            broadcasts: HashMap::new(),
            media_objects: HashMap::new(),
        }
    }
}

macro_rules! userdata {
    ($t:ty, |$x:ident| $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                let $x = self;
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", self.class().name, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}

/// The three objects there is one of: ZomboidRadio, its RadioScriptManager and its RecordedMedia.
struct RadioObject(&'static str);
userdata!(RadioObject, |x| x.0);

/// zombie.radio.scripting.RadioChannel or DynamicRadioChannel.
struct ChannelObject {
    me: Weak<ChannelObject>,
    dynamic: bool,
    at: RefCell<ChannelAt>,
}
impl ChannelObject {
    fn new(dynamic: bool, at: ChannelAt) -> Rc<Self> {
        let at = RefCell::new(at);
        Rc::new_cyclic(|me| ChannelObject {
            me: me.clone(),
            dynamic,
            at,
        })
    }
}
enum ChannelAt {
    /// not (or no longer) in the script manager
    Own(Box<RadioChannel>),
    /// the script manager's channel of this frequency
    Managed(i32),
}
userdata!(ChannelObject, |x| if x.dynamic {
    DYNAMIC_CHANNEL
} else {
    CHANNEL
});

/// zombie.radio.scripting.RadioBroadCast: its own until a channel or another broadcast takes it into the arena.
struct BroadcastObject {
    me: Weak<BroadcastObject>,
    at: RefCell<BroadcastAt>,
}
impl BroadcastObject {
    fn new(at: BroadcastAt) -> Rc<Self> {
        let at = RefCell::new(at);
        Rc::new_cyclic(|me| BroadcastObject { me: me.clone(), at })
    }
}
enum BroadcastAt {
    Own(Box<RadioBroadCast>),
    Arena(BroadcastId),
}
userdata!(BroadcastObject, |_x| BROADCAST);

/// zombie.radio.scripting.RadioLine. A broadcast copies the line it is given (the original shares it; nothing in the
/// game's Lua changes a line after adding it).
struct LineObject(RefCell<RadioLine>);
userdata!(LineObject, |_x| LINE);

/// zombie.radio.media.MediaData, by its position in the library.
struct MediaObject(usize);
userdata!(MediaObject, |_x| MEDIA_DATA);

struct MediaLineObject(MediaLineData);
userdata!(MediaLineObject, |_x| MEDIA_LINE);

fn one(s: &Rc<JavaStatics>, class: &'static str) -> Object {
    s.singleton(class, || ud(Rc::new(RadioObject(class))))
}

/// The script manager, null before Init.
fn manager<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut RadioScriptManager) -> T,
) -> Result<T, Fail> {
    let mut r = s.state.radio.borrow_mut();
    r.radio.script_manager.as_mut().map(f).ok_or_else(npe)
}

/// The Lua object of the script manager's channel `frequency`.
fn channel_object(s: &Rc<JavaStatics>, frequency: i32) -> Option<Rc<ChannelObject>> {
    let mut r = s.state.radio.borrow_mut();
    let dynamic = r.radio.script_manager.as_ref()?.channel(frequency)?.dynamic;
    let o = r.channels.entry(frequency);
    let o = o.or_insert_with(|| ChannelObject::new(dynamic, ChannelAt::Managed(frequency)));
    Some(o.clone())
}

/// Runs `f` on the receiver's channel.
fn channel<T>(
    s: &Rc<JavaStatics>,
    cf: &Frame,
    f: impl FnOnce(&mut RadioChannel) -> T,
) -> Result<T, Fail> {
    with_this!(cf, ChannelObject, o, {
        let mut at = o.at.borrow_mut();
        match &mut *at {
            ChannelAt::Own(c) => Ok(f(c)),
            ChannelAt::Managed(frequency) => {
                manager(s, |m| m.channel_mut(*frequency).map(f))?.ok_or_else(npe)
            }
        }
    })
}

fn broadcast_object(s: &Rc<JavaStatics>, id: BroadcastId) -> Rc<BroadcastObject> {
    let mut r = s.state.radio.borrow_mut();
    let o = r
        .broadcasts
        .entry(id)
        .or_insert_with(|| BroadcastObject::new(BroadcastAt::Arena(id)));
    o.clone()
}

/// Runs `f` on the receiver's broadcast.
fn broadcast<T>(
    s: &Rc<JavaStatics>,
    cf: &Frame,
    f: impl FnOnce(&mut RadioBroadCast) -> T,
) -> Result<T, Fail> {
    with_this!(cf, BroadcastObject, o, {
        let mut at = o.at.borrow_mut();
        match &mut *at {
            BroadcastAt::Own(b) => Ok(f(b)),
            BroadcastAt::Arena(id) => manager(s, |m| f(m.broadcasts.get_mut(*id))),
        }
    })
}

/// A RadioBroadCast argument in the arena (None: nil).
fn broadcast_arg(s: &Rc<JavaStatics>, cf: &Frame, i: i32) -> Result<Option<BroadcastId>, Fail> {
    let u = match cf.get(i) {
        Object::Nil => return Ok(None),
        Object::Userdata(u) if u.as_any().is::<BroadcastObject>() => u,
        o => return Err(type_error("RadioBroadCast", &o)),
    };
    let o = u
        .as_any()
        .downcast_ref::<BroadcastObject>()
        .ok_or_else(npe)?;
    let mut at = o.at.borrow_mut();
    let id = match &*at {
        BroadcastAt::Arena(id) => return Ok(Some(*id)),
        BroadcastAt::Own(b) => manager(s, |m| m.broadcasts.add((**b).clone()))?,
    };
    *at = BroadcastAt::Arena(id);
    let mut r = s.state.radio.borrow_mut();
    r.broadcasts.extend(o.me.upgrade().map(|me| (id, me)));
    Ok(Some(id))
}

fn category_arg(cf: &Frame, i: i32) -> Result<ChannelCategory, Fail> {
    let o = cf.get(i);
    if let Object::Userdata(u) = &o {
        if let Some(e) = u.as_any().downcast_ref::<JavaEnum>() {
            if e.class.name == CATEGORY {
                return ChannelCategory::value_of(e.name).map_err(|_| npe());
            }
        }
    }
    match o {
        // RadioChannel.<init> compares it with ==, then ChannelCategory.name() is a NullPointerException later
        Object::Nil => Err(npe()),
        o => Err(type_error("ChannelCategory", &o)),
    }
}

fn media_object(s: &Rc<JavaStatics>, at: Option<usize>) -> Option<Rc<MediaObject>> {
    let mut r = s.state.radio.borrow_mut();
    at.map(|at| {
        let o = r.media_objects.entry(at);
        o.or_insert_with(|| Rc::new(MediaObject(at))).clone()
    })
}

/// The Lua value of the medium `at` of the library, nil for None
pub(super) fn media_value(s: &Rc<JavaStatics>, at: Option<usize>) -> Object {
    media_object(s, at).map_or(Object::Nil, ud)
}

/// RecordedMedia.getMediaData(id)
pub(super) fn media_of_id(s: &Rc<JavaStatics>, id: &str) -> Option<Rc<dyn Userdata>> {
    let at = s.state.radio.borrow().media.get_media_data(id);
    media_object(s, at).map(|m| m as Rc<dyn Userdata>)
}

/// Runs `f` on the receiver's MediaData.
fn media<T>(
    s: &Rc<JavaStatics>,
    cf: &Frame,
    f: impl FnOnce(&mut MediaData) -> T,
) -> Result<T, Fail> {
    with_this!(cf, MediaObject, o, {
        let mut r = s.state.radio.borrow_mut();
        r.media.media.get_mut(o.0).map(f).ok_or_else(npe)
    })
}

/// A MediaData argument (None: nil).
pub(super) fn media_arg(cf: &Frame, i: i32) -> Result<Option<usize>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<MediaObject>() => {
            Ok(u.as_any().downcast_ref::<MediaObject>().map(|m| m.0))
        }
        o => Err(type_error("MediaData", &o)),
    }
}

/// `Translator.getText(key)`, null for a null key.
fn translated(s: &Rc<JavaStatics>, cf: &Frame, key: Option<String>) -> Ret {
    let text = match key {
        Some(k) => Some(translator_get_text(s, &k, &[])?),
        None => None,
    };
    ret_str(cf, text.as_deref())
}

/// `Translator.getTextMediaEN(key)`, null for a null key.
fn english(s: &Rc<JavaStatics>, cf: &Frame, key: Option<String>) -> Ret {
    let client = s.state.client.borrow().clone();
    let text = key.map(|k| match &client {
        Some(c) => c.translator.borrow_mut().get_text_media_en(&k),
        None => k,
    });
    ret_str(cf, text.as_deref())
}

/// Runs `f` with the Rand of the original's static `Rand`.
fn with_rand<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut RadioState, &mut RandAbstract<CellularAutomatonRng>) -> T,
) -> Result<T, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let mut rand = client.rand_standard.borrow_mut();
    Ok(f(&mut s.state.radio.borrow_mut(), &mut rand))
}

/// zombie.radio.ZomboidRadio.Reset: no instance and no script manager; the statics stay.
pub fn reset(s: &Rc<JavaStatics>) {
    super::radio_devices::reset(&s.state);
    let mut r = s.state.radio.borrow_mut();
    let old = std::mem::take(&mut *r);
    r.radio.post_radio_silence = old.radio.post_radio_silence;
    r.radio.disable_broadcasting = old.radio.disable_broadcasting;
    r.radio.louisville_obfuscation = old.radio.louisville_obfuscation;
    r.disable_line_learning = old.disable_line_learning;
}

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getZomboidRadio: `ZomboidRadio.hasInstance() ? ZomboidRadio.getInstance() : null`;
        // the instance is made by the load's first `getInstance()`, which no Lua runs before
        "getZomboidRadio" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, one(s, RADIO))
        },
        _ => return None,
    })
}

/// The statics and constructors.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    fn new_channel(cf: &Frame, n: i32, dynamic: bool) -> Ret {
        // without a guid the original makes a random one (UUID.randomUUID)
        want_args(n, false, 4)?;
        let make = if dynamic {
            RadioChannel::new_dynamic
        } else {
            RadioChannel::new
        };
        let c = make(
            &string_arg_nn(cf, 0)?,
            int_arg(cf, 1)?,
            category_arg(cf, 2)?,
            &string_arg_nn(cf, 3)?,
        );
        ret(
            cf,
            ud(ChannelObject::new(dynamic, ChannelAt::Own(Box::new(c)))),
        )
    }
    Some(match (class, name) {
        (RADIO, "getInstance") => |s, _, cf, _| ret(cf, one(s, RADIO)),
        (RADIO, "hasInstance") => |_, _, cf, _| ret_bool(cf, true),
        (RADIO, "isStaticSound") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            ret_bool(cf, is_static_sound(string_arg(cf, 0)?.as_deref()))
        },
        (CHANNEL, "new") => |_, _, cf, n| new_channel(cf, n, false),
        (DYNAMIC_CHANNEL, "new") => |_, _, cf, n| new_channel(cf, n, true),
        (BROADCAST, "new") => |_, _, cf, n| {
            want_args(n, false, 3)?;
            let b = RadioBroadCast::new(&string_arg_nn(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            ret(cf, ud(BroadcastObject::new(BroadcastAt::Own(Box::new(b)))))
        },
        // RadioLine(txt, r, g, b) and RadioLine(txt, r, g, b, fx)
        (LINE, "new") => |_, _, cf, n| {
            let fx = match n {
                4 => None,
                _ => {
                    want_args(n, false, 5)?;
                    string_arg(cf, 4)?
                }
            };
            let line = RadioLine::new(
                string_arg(cf, 0)?.as_deref(),
                float_arg(cf, 1)?,
                float_arg(cf, 2)?,
                float_arg(cf, 3)?,
                fx.as_deref(),
            );
            ret(cf, ud(Rc::new(LineObject(RefCell::new(line)))))
        },
        (RECORDED_MEDIA, "getMediaTypeForCategory") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let c = string_arg(cf, 0)?;
            let t = crate::zombie::radio::media::recorded_media::get_media_type_for_category(
                c.as_deref(),
            );
            ret_int(cf, t.into())
        },
        _ => return None,
    })
}

/// The methods of the radio's objects.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        RADIO => radio_method(name),
        SCRIPT_MANAGER => script_manager_method(name),
        CHANNEL | DYNAMIC_CHANNEL => channel_method(name),
        BROADCAST => broadcast_method(name),
        LINE => line_method(name),
        RECORDED_MEDIA => recorded_media_method(name),
        MEDIA_DATA => media_data_method(name),
        MEDIA_LINE => media_line_method(name),
        _ => None,
    }
}

fn radio_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getScriptManager" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let has = s.state.radio.borrow().radio.script_manager.is_some();
            ret(
                cf,
                if has {
                    one(s, SCRIPT_MANAGER)
                } else {
                    Object::Nil
                },
            )
        },
        "getRecordedMedia" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, one(s, RECORDED_MEDIA))
        },
        "getDaysSinceStart" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, s.state.radio.borrow().radio.days_since_start)
        },
        // addChannelName(name, frequency, category) overwrites
        "addChannelName" => |s, _, cf, n| {
            let overwrite = match n {
                4 => true,
                _ => {
                    want_args(n, true, 4)?;
                    bool_arg(cf, 4)?
                }
            };
            let (name, frequency) = (string_arg_nn(cf, 1)?, int_arg(cf, 2)?);
            let category = string_arg_nn(cf, 3)?;
            let mut r = s.state.radio.borrow_mut();
            r.radio
                .names
                .add_channel_name(&name, frequency, &category, overwrite);
            Ok(0)
        },
        "removeChannelName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let frequency = int_arg(cf, 1)?;
            let mut r = s.state.radio.borrow_mut();
            r.radio.names.remove_channel_name(frequency);
            Ok(0)
        },
        "getChannelName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let frequency = int_arg(cf, 1)?;
            let r = s.state.radio.borrow();
            let name = r.radio.names.get_channel_name(frequency);
            ret_str(cf, name.map(String::as_str))
        },
        "getRandomFrequency" => |s, _, cf, n| {
            let (min, max) = match n {
                1 => (88000, 108_000),
                _ => {
                    want_args(n, true, 2)?;
                    (int_arg(cf, 1)?, int_arg(cf, 2)?)
                }
            };
            let f = with_rand(s, |r, rand| {
                r.radio.names.get_random_frequency(min, max, rand)
            })?;
            ret_int(cf, f)
        },
        "getRandomBzztFzzt" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_rand(s, |_, rand| ZomboidRadio::get_random_bzzt_fzzt(rand))?;
            ret_str(cf, Some(t))
        },
        "scrambleString" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let (msg, intensity) = (string_arg_nn(cf, 1)?, int_arg(cf, 2)?);
            let (ignore, custom) = (bool_arg(cf, 3)?, string_arg(cf, 4)?);
            let t = with_rand(s, |r, rand| {
                (r.radio).scramble_string(&msg, intensity, ignore, custom.as_deref(), rand)
            })?;
            ret_str(cf, Some(&t))
        },
        "computerize" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let msg = string_arg_nn(cf, 1)?;
            let t = with_rand(s, |_, rand| ZomboidRadio::computerize(&msg, rand))?;
            ret_str(cf, Some(&t))
        },
        "PlayerListensChannel" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (channel, mode, tv) = (int_arg(cf, 1)?, bool_arg(cf, 2)?, bool_arg(cf, 3)?);
            let mut r = s.state.radio.borrow_mut();
            r.radio.player_listens_channel(channel, mode, tv);
            Ok(0)
        },
        "setDisableBroadcasting" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.radio.borrow_mut().radio.disable_broadcasting = bool_arg(cf, 1)?;
            Ok(0)
        },
        "getDisableBroadcasting" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, s.state.radio.borrow().radio.disable_broadcasting)
        },
        "setDisableMediaLineLearning" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.radio.borrow_mut().disable_line_learning = bool_arg(cf, 1)?;
            Ok(0)
        },
        "getDisableMediaLineLearning" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, s.state.radio.borrow().disable_line_learning)
        },
        _ => return None,
    })
}

fn script_manager_method(name: &str) -> Option<Imp> {
    Some(match name {
        // getChannelsList: the channels in their LinkedHashMap's order
        "getChannelsList" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let keys: Vec<i32> = manager(s, |m| m.channels.iter().map(|(f, _)| *f).collect())?;
            let list = keys
                .into_iter()
                .filter_map(|f| channel_object(s, f).map(ud))
                .collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(list)))))
        },
        "getRadioChannel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let uuid = string_arg(cf, 1)?;
            let found = manager(s, |m| {
                let c = uuid.as_deref().and_then(|u| m.get_radio_channel(u));
                c.map(|c| c.frequency)
            })?;
            ret_opt(cf, found.and_then(|f| channel_object(s, f)))
        },
        "getCurrentTimeStamp" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, manager(s, |m| m.current_time_stamp)?)
        },
        "AddChannel" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let overwrite = bool_arg(cf, 2)?;
            let u = match cf.get(1) {
                Object::Userdata(u) if u.as_any().is::<ChannelObject>() => u,
                // a null channel is only logged
                Object::Nil => return Ok(0),
                o => return Err(type_error("RadioChannel", &o)),
            };
            let o = u.as_any().downcast_ref::<ChannelObject>().ok_or_else(npe)?;
            let own = match &*o.at.borrow() {
                ChannelAt::Own(c) => (**c).clone(),
                ChannelAt::Managed(f) => manager(s, |m| m.channel(*f).cloned())?.ok_or_else(npe)?,
            };
            let frequency = own.frequency;
            let mut r = s.state.radio.borrow_mut();
            let r = &mut *r;
            let old = r
                .radio
                .script_manager
                .as_ref()
                .ok_or_else(npe)?
                .channel(frequency)
                .cloned();
            if !r.radio.add_channel(own, overwrite) {
                return Ok(0);
            }
            // a channel that lost its place lives on in the Lua that holds it
            if let (Some(old), Some(before)) = (old, r.channels.remove(&frequency)) {
                if !std::ptr::eq(&*before, o) {
                    *before.at.borrow_mut() = ChannelAt::Own(Box::new(old));
                }
            }
            *o.at.borrow_mut() = ChannelAt::Managed(frequency);
            r.channels.extend(o.me.upgrade().map(|me| (frequency, me)));
            Ok(0)
        },
        "RemoveChannel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let frequency = int_arg(cf, 1)?;
            let mut r = s.state.radio.borrow_mut();
            let r = &mut *r;
            let m = r.radio.script_manager.as_mut().ok_or_else(npe)?;
            let old = m.channel(frequency).cloned();
            m.remove_channel(frequency, &mut r.radio.names);
            if let (Some(old), Some(o)) = (old, r.channels.remove(&frequency)) {
                *o.at.borrow_mut() = ChannelAt::Own(Box::new(old));
            }
            Ok(0)
        },
        _ => return None,
    })
}

fn channel_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$c:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                $ret(cf, channel(s, cf, |$c| $body)?)
            }
        };
    }
    macro_rules! text {
        (|$c:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                ret_str(cf, channel(s, cf, |$c| $body)?.as_deref())
            }
        };
    }
    Some(match name {
        "getGUID" => text!(|c| Some(c.guid.clone())),
        "GetName" => text!(|c| Some(c.name.clone())),
        "getLastAiredLine" => text!(|c| Some(c.last_aired_line.clone())),
        "getLastBroadcastID" => text!(|c| c.last_broadcast_id.clone()),
        "GetFrequency" => get!(ret_int, |c| c.frequency),
        "getCurrentScriptLoop" => get!(ret_int, |c| c.current_script_loop),
        "getCurrentScriptMaxLoops" => get!(ret_int, |c| c.current_script_max_loops),
        "IsTv" => get!(ret_bool, |c| c.is_tv),
        "isTimeSynced" => get!(ret_bool, |c| c.is_time_synced),
        "isVanilla" => get!(ret_bool, |c| c.is_vanilla()),
        "GetPlayerIsListening" => get!(ret_bool, |c| c.player_is_listening),
        "getAirCounterMultiplier" => get!(ret_float, |c| c.air_counter_multiplier()),
        "GetCategory" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = channel(s, cf, |c| c.category)?;
            let c = super::exposed_client::enum_constant(s, CATEGORY, Some(c.name()));
            ret(cf, c)
        },
        "setAirCounterMultiplier" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let m = float_arg(cf, 1)?;
            channel(s, cf, |c| c.set_air_counter_multiplier(m))?;
            Ok(0)
        },
        "setTimeSynced" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            channel(s, cf, |c| c.is_time_synced = v)?;
            Ok(0)
        },
        "setLouisvilleObfuscate" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            channel(s, cf, |c| c.louisville_obfuscate = v)?;
            Ok(0)
        },
        "setActiveScriptNull" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            channel(s, cf, RadioChannel::set_active_script_null)?;
            Ok(0)
        },
        "getAiringBroadcast" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = channel(s, cf, |c| c.airing_broadcast)?;
            ret_opt(cf, id.map(|id| broadcast_object(s, id)))
        },
        "setAiringBroadcast" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = broadcast_arg(s, cf, 1)?;
            channel(s, cf, |c| c.airing_broadcast = id)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn broadcast_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getID" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&broadcast(s, cf, |b| b.id.clone())?))
        },
        "getStartStamp" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, broadcast(s, cf, |b| b.start_stamp)?)
        },
        "getEndStamp" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, broadcast(s, cf, |b| b.end_stamp)?)
        },
        "getCurrentLineNumber" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, broadcast(s, cf, |b| b.current_line_number())?)
        },
        "setCurrentLineNumber" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let line = int_arg(cf, 1)?;
            broadcast(s, cf, |b| b.set_current_line_number(line))?;
            Ok(0)
        },
        "PeekNextLineText" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&broadcast(s, cf, |b| b.peek_next_line_text())?))
        },
        "AddRadioLine" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let line = match cf.get(1) {
                Object::Nil => return Ok(0),
                Object::Userdata(u) if u.as_any().is::<LineObject>() => {
                    let l = u.as_any().downcast_ref::<LineObject>().ok_or_else(npe)?;
                    let line = l.0.borrow().clone();
                    line
                }
                o => return Err(type_error("RadioLine", &o)),
            };
            broadcast(s, cf, |b| b.add_radio_line(line))?;
            Ok(0)
        },
        "getLines" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let lines = broadcast(s, cf, |b| b.lines.clone())?;
            let list = lines
                .into_iter()
                .map(|l| ud(Rc::new(LineObject(RefCell::new(l)))))
                .collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(list)))))
        },
        "setPreSegment" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = broadcast_arg(s, cf, 1)?;
            broadcast(s, cf, |b| b.pre_segment = id)?;
            Ok(0)
        },
        "setPostSegment" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = broadcast_arg(s, cf, 1)?;
            broadcast(s, cf, |b| b.post_segment = id)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn line_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getR" => |_, _, cf, _| with_this!(cf, LineObject, l, ret_float(cf, l.0.borrow().r)),
        "getG" => |_, _, cf, _| with_this!(cf, LineObject, l, ret_float(cf, l.0.borrow().g)),
        "getB" => |_, _, cf, _| with_this!(cf, LineObject, l, ret_float(cf, l.0.borrow().b)),
        "getText" => {
            |_, _, cf, _| with_this!(cf, LineObject, l, ret_str(cf, Some(&l.0.borrow().text)))
        }
        "getEffectsString" => {
            |_, _, cf, _| with_this!(cf, LineObject, l, ret_str(cf, Some(&l.0.borrow().effects)))
        }
        "isCustomAirTime" => |_, _, cf, _| {
            with_this!(
                cf,
                LineObject,
                l,
                ret_bool(cf, l.0.borrow().is_custom_air_time())
            )
        },
        "getAirTime" => {
            |_, _, cf, _| with_this!(cf, LineObject, l, ret_float(cf, l.0.borrow().air_time()))
        }
        "setAirTime" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_this!(cf, LineObject, l, l.0.borrow_mut().set_air_time(v));
            Ok(0)
        },
        "setText" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg_nn(cf, 1)?;
            with_this!(cf, LineObject, l, l.0.borrow_mut().text = v);
            Ok(0)
        },
        _ => return None,
    })
}

/// The Lua list of the media `keep` takes, by translated name.
fn all_media(s: &Rc<JavaStatics>, cf: &Frame, keep: impl Fn(&MediaData) -> bool) -> Ret {
    let keys: Vec<Option<String>> = {
        let r = s.state.radio.borrow();
        r.media
            .media
            .iter()
            .map(|m| m.item_display_name.clone())
            .collect()
    };
    let mut names = Vec::with_capacity(keys.len());
    for k in keys {
        names.push(translator_get_text(s, &k.ok_or_else(npe)?, &[])?);
    }
    let found = s.state.radio.borrow().media.get_all_media(keep, &names);
    let list = found
        .into_iter()
        .filter_map(|at| media_object(s, Some(at)).map(ud))
        .collect();
    ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(list)))))
}

fn recorded_media_method(name: &str) -> Option<Imp> {
    Some(match name {
        "register" => |s, _, cf, n| {
            want_args(n, true, 4)?;
            let (category, id) = (string_arg_nn(cf, 1)?, string_arg_nn(cf, 2)?);
            let (display, spawning) = (string_arg(cf, 3)?, int_arg(cf, 4)?);
            let at = s
                .state
                .radio
                .borrow_mut()
                .media
                .register(&category, &id, display, spawning);
            if at.is_none() {
                s.loader.borrow_mut().log.push(format!(
                    "RecordeMedia -> MediaData id already exists : {id}"
                ));
            }
            ret_opt(cf, media_object(s, at))
        },
        "getCategories" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = s.state.radio.borrow();
            let list = r.media.categories.iter().map(|(c, _)| Object::str(c));
            let list = ArrayListObject(RefCell::new(list.collect()));
            ret(cf, ud(Rc::new(list)))
        },
        "getAllMediaForType" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let kind = int_arg(cf, 1)? as i8;
            all_media(s, cf, |m| m.get_media_type() == kind)
        },
        "getAllMediaForCategory" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let category = string_arg_nn(cf, 1)?;
            all_media(s, cf, |m| {
                (m.category.as_deref())
                    .is_some_and(|c| crate::java::equals_ignore_case(&category, c))
            })
        },
        "getMediaData" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            let at = id.and_then(|id| s.state.radio.borrow().media.get_media_data(&id));
            ret_opt(cf, media_object(s, at))
        },
        "getMediaDataFromIndex" => |_, _, cf, n| {
            // no Lua number becomes a short, so the original always refuses the call
            want_args(n, true, 1)?;
            Err(type_error("short", &cf.get(1)))
        },
        "getIndexForMediaData" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let at = media_arg(cf, 1)?.ok_or_else(npe)?;
            let index = s.state.radio.borrow().media.get_index_for_media_data(at);
            ret_int(cf, index.into())
        },
        "getRandomFromCategory" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let category = string_arg_nn(cf, 1)?;
            let at = with_rand(s, |r, rand| {
                r.media.get_random_from_category(&category, rand)
            })?
            .map_err(|_| npe())?;
            ret_opt(cf, media_object(s, at))
        },
        // hasListenedToLine(player, guid) and hasListenedToAll(player, mediaData; a null player is the first one)
        "hasListenedToLine" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let guid = string_arg(cf, 2)?;
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            let p = u
                .as_any()
                .downcast_ref::<super::exposed_player::IsoPlayerObject>()
                .ok_or_else(npe)?;
            let known = guid.is_some_and(|g| p.player.borrow().known_media_lines.contains(&g));
            ret_bool(cf, known)
        },
        "hasListenedToAll" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let player = match cf.get(1) {
                Object::Nil => s.state.iso_players.borrow()[0].clone(),
                o => Some(o),
            };
            let (Some(Object::Userdata(u)), Some(at)) = (player, media_arg(cf, 2)?) else {
                return ret_bool(cf, false);
            };
            let p = u
                .as_any()
                .downcast_ref::<super::exposed_player::IsoPlayerObject>()
                .ok_or_else(npe)?;
            let p = p.player.borrow();
            let r = s.state.radio.borrow();
            let lines = &r.media.media[at].lines;
            let all = lines
                .iter()
                .all(|l| (l.text.as_ref()).is_some_and(|t| p.known_media_lines.contains(t)));
            ret_bool(cf, all && !lines.is_empty())
        },
        _ => return None,
    })
}

fn media_data_method(name: &str) -> Option<Imp> {
    macro_rules! texts {
        ($field:ident: $has:literal, $set:literal, $en:literal, $translated:literal) => {
            match name {
                $has => {
                    return Some(|s, _, cf, n| {
                        want_args(n, true, 0)?;
                        ret_bool(cf, media(s, cf, |m| m.$field.is_some())?)
                    })
                }
                $set => {
                    return Some(|s, _, cf, n| {
                        want_args(n, true, 1)?;
                        let v = string_arg(cf, 1)?;
                        media(s, cf, |m| m.$field = v)?;
                        Ok(0)
                    })
                }
                $en => {
                    return Some(|s, _, cf, n| {
                        want_args(n, true, 0)?;
                        let key = media(s, cf, |m| m.$field.clone())?;
                        english(s, cf, key)
                    })
                }
                $translated => {
                    return Some(|s, _, cf, n| {
                        want_args(n, true, 0)?;
                        let key = media(s, cf, |m| m.$field.clone())?;
                        translated(s, cf, key)
                    })
                }
                _ => {}
            }
        };
    }
    texts!(title: "hasTitle", "setTitle", "getTitleEN", "getTranslatedTitle");
    texts!(subtitle: "hasSubTitle", "setSubtitle", "getSubtitleEN", "getTranslatedSubTitle");
    texts!(author: "hasAuthor", "setAuthor", "getAuthorEN", "getTranslatedAuthor");
    texts!(extra: "hasExtra", "setExtra", "getExtraEN", "getTranslatedExtra");
    Some(match name {
        "addLine" => |s, _, cf, n| {
            want_args(n, true, 5)?;
            let line = MediaLineData::new(
                string_arg(cf, 1)?,
                float_arg(cf, 2)?,
                float_arg(cf, 3)?,
                float_arg(cf, 4)?,
                string_arg(cf, 5)?,
            );
            media(s, cf, |m| m.lines.push(line))?;
            Ok(0)
        },
        "getLineCount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, media(s, cf, |m| m.lines.len() as i32)?)
        },
        "getLine" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let line = media(s, cf, |m| m.get_line(i).cloned())?;
            ret_opt(cf, line.map(|l| Rc::new(MediaLineObject(l))))
        },
        "getTranslatedItemDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let key = media(s, cf, |m| m.item_display_name.clone())?;
            translated(s, cf, Some(key.ok_or_else(npe)?))
        },
        "getId" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&media(s, cf, |m| m.id.clone())?))
        },
        "getCategory" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, media(s, cf, |m| m.category.clone())?.as_deref())
        },
        "getIndex" | "getIndexForLua" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, media(s, cf, |m| m.index)?.into())
        },
        "getSpawning" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, media(s, cf, |m| m.spawning)?)
        },
        "getMediaType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, media(s, cf, |m| m.get_media_type())?.into())
        },
        _ => return None,
    })
}

fn media_line_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getR" => |_, _, cf, _| with_this!(cf, MediaLineObject, l, ret_float(cf, l.0.r)),
        "getG" => |_, _, cf, _| with_this!(cf, MediaLineObject, l, ret_float(cf, l.0.g)),
        "getB" => |_, _, cf, _| with_this!(cf, MediaLineObject, l, ret_float(cf, l.0.b)),
        "getCodes" => {
            |_, _, cf, _| with_this!(cf, MediaLineObject, l, ret_str(cf, l.0.codes.as_deref()))
        }
        "getTextGuid" => {
            |_, _, cf, _| with_this!(cf, MediaLineObject, l, ret_str(cf, l.0.text.as_deref()))
        }
        "getTranslatedText" => |s, _, cf, _| {
            with_this!(cf, MediaLineObject, l, {
                translated(s, cf, Some(l.0.text.clone().ok_or_else(npe)?))
            })
        },
        "getColor" => |_, _, cf, _| {
            with_this!(cf, MediaLineObject, l, {
                let color = crate::zombie::core::color::Color {
                    r: l.0.r,
                    g: l.0.g,
                    b: l.0.b,
                    a: 1.0,
                };
                ret(cf, ud(Rc::new(ColorObject(RefCell::new(color)))))
            })
        },
        _ => return None,
    })
}

/// The Translator lent one text at a time: the `OnLoadRadioScripts` handlers call getText too.
struct Texts<'a>(&'a RefCell<Translator>);

impl RadioText for Texts<'_> {
    fn text(&mut self, key: &str) -> Result<String, String> {
        self.0.borrow_mut().get_text(key, &[])
    }
}

impl Session<'_> {
    /// zombie.radio.ZomboidRadio.Init(savedWorldVersion) in single player: `RecordedMedia.init` (its
    /// `recorded_media.bin` is kept in `RadioState::media_file`: a load writes nothing here), then the radio scripts with
    /// the `OnLoadRadioScripts` handlers. The save's `radio/data` folder is likewise the saving host's to make.
    pub(super) fn radio_init(&mut self, saved_world_version: i32) -> Result<(), String> {
        let client = self.client()?;
        let statics = self.s.lm.statics.clone();
        // RecordedMedia.init
        let data = self.read_save_file("recorded_media.bin");
        let r = (statics.state.radio.borrow_mut().media).load(data.as_deref());
        self.load.logged.extend(r.err());
        let media = one(&statics, RECORDED_MEDIA);
        self.trigger("OnInitRecordedMedia", &[media])?;
        {
            let mut r = statics.state.radio.borrow_mut();
            self.load.logged.extend(r.media.fill_spawn_tables());
            r.media_file = r.media.save();
        }
        let saved = statics.state.radio.borrow().media.saved.clone();
        self.with_tables(|t| t.recorded_media = saved);

        let time_since_apo = {
            let o = self.sandbox()?;
            let o = o.0.borrow();
            o.get_int("TimeSinceApo")
                .ok_or("no sandbox option TimeSinceApo")?
        };
        let (nights_survived, hour) = {
            let t = self.s.game_time();
            (t.nights_survived, t.get_hour())
        };
        let radio_save = self.read_save_file("radio/data/RADIO_SAVE.txt");
        let game_mode = GameLoadingHost::game_mode(self.s);
        let root = self.s.lm.loader.borrow().game_root().to_path_buf();
        let inputs = InitInputs {
            saved_world_version,
            time_since_apo,
            nights_survived,
            hour,
            game_mode: &game_mode,
            radio_save: radio_save.as_deref(),
        };
        // the handlers reach the radio and the Rand through Lua, so both go back to their places while they run
        let mut radio = std::mem::replace(
            &mut statics.state.radio.borrow_mut().radio,
            ZomboidRadio::new(GameMode::SinglePlayer, hour),
        );
        let mut rand = client.rand_standard.borrow().clone();
        let mut fired = Ok(());
        let r = radio.init(
            &root,
            &inputs,
            &mut Texts(&client.translator),
            &mut rand,
            &mut |radio, new_game, rand| {
                let swap = |radio: &mut ZomboidRadio, rand: &mut _| {
                    std::mem::swap(radio, &mut statics.state.radio.borrow_mut().radio);
                    std::mem::swap(rand, &mut *client.rand_standard.borrow_mut());
                };
                swap(radio, rand);
                let args = [one(&statics, SCRIPT_MANAGER), Object::Boolean(new_game)];
                fired = self.trigger("OnLoadRadioScripts", &args);
                swap(radio, rand);
            },
        );
        *client.rand_standard.borrow_mut() = rand;
        statics.state.radio.borrow_mut().radio = radio;
        // ExceptionLogger.logException: Init goes on
        self.load.logged.extend(r.err());
        fired
    }
}
