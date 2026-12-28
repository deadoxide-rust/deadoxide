//! The sound of a client whose `Core.soundDisabled` is false, as Lua reaches it: `getSoundManager()` (zombie.SoundManager),
//! a character's `getEmitter()` (CharacterSoundEmitter), `getWorld():getFreeEmitter()` (FMODSoundEmitter), what
//! `PlayWorldSound` returns (FMODAudio), `square:playSound`, and the sound methods of IsoPlayer.
//!
//! The host attaches an `AudioHost` to the Lua state; without one the state is the `-nosound` client (the Dummy
//! classes), as the oracles of the Lua session run the original.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    this, type_error, ud, want_args, ArrayListObject, CoreObject,
};
use super::exposed_player::{GridSquareObject, IsoPlayerObject};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use super::item_place::not_ported;
use crate::fmod::fmod::fmod_sound_emitter::{
    AbsolutePath, FmodSoundEmitter, FmodTables, SoundCore,
};
use crate::fmod::javafmod::Javafmod;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::audio::ambient_stream_manager::{AmbientFacts, AmbientStreamManager};
use crate::zombie::audio::ambient_walls::FmodAmbientWalls;
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::audio::fire_sounds::FireSounds;
use crate::zombie::audio::flies_sound::FliesSound;
use crate::zombie::audio::meta_sounds::MetaSounds;
use crate::zombie::audio::music_status::MusicStatus;
use crate::zombie::audio::object_ambient_emitters::{ObjectAmbientEmitters, TreeSoundManager};
use crate::zombie::audio::player_sounds::PlayerSounds;
use crate::zombie::audio::sound_manager::{music_globals, SoundManager, SoundOptions};
use crate::zombie::audio::zombie_sounds::ZombieSounds;
use crate::zombie::iso::fish_splash::Splashes;
use crate::zombie::iso::helicopter::HelicopterSound;
use crate::zombie::lua::exposed_client::{MusicIntensityConfigObject, MusicThreatConfigObject};
use crate::zombie::scripting::script_manager::ScriptManager;

pub const SOUND_MANAGER: &str = "zombie.SoundManager";
pub const CHARACTER_EMITTER: &str = "zombie.characters.CharacterSoundEmitter";
const EMITTER: &str = "fmod.fmod.FMODSoundEmitter";
const AUDIO: &str = "fmod.fmod.FMODAudio";

/// The sound statics of the client: SoundManager.instance with its emitters, and the local player's.
pub struct AudioHost {
    pub system: RefCell<AudioSystem>,
    pub player: RefCell<PlayerSounds>,
    pub zombies: RefCell<ZombieSounds>,
    pub ambience: RefCell<Ambience>,
    /// SoundManager.parameterMusicState, when Lua sets it (the session's loading host takes it)
    pub music_state: Cell<Option<&'static str>>,
    /// The Lua value of each emitter (one per emitter: Lua compares them by identity)
    emitters: RefCell<HashMap<EmitterId, Rc<EmitterObject>>>,
    /// The mods whose sounds `system` has (`getModIDs`)
    mods: RefCell<Vec<String>>,
}

/// The world's ambience: AmbientStreamManager, FMODAmbientWalls, ObjectAmbientEmitters, IsoMovingObject.treeSoundMgr and the
/// player's music statuses.
#[derive(Default)]
pub struct Ambience {
    pub manager: AmbientStreamManager,
    pub walls: FmodAmbientWalls,
    pub objects: ObjectAmbientEmitters,
    pub trees: TreeSoundManager,
    pub fires: FireSounds,
    pub flies: FliesSound,
    pub music: MusicStatus,
    pub meta: MetaSounds,
    pub helicopter: HelicopterSound,
    pub splashes: Splashes,
    /// What the player hears this frame: the values of the global parameters and the facts they came from
    pub frame: Option<(Vec<(&'static str, f32)>, AmbientFacts)>,
}

impl AudioHost {
    /// GameWindow.init's sound part: FMODManager.init (the caller's `fmod` and its `tables`), the sounds of the
    /// scripts, the volumes of the options.
    pub fn new(
        fmod: Box<dyn Javafmod>,
        tables: FmodTables,
        scripts: &ScriptManager,
        rand: Rc<dyn Fn(i32) -> i32>,
        absolute_path: AbsolutePath,
        options: &SoundOptions,
    ) -> AudioHost {
        let mut a = AudioSystem::new(fmod, tables);
        a.core.rand = rand;
        a.core.absolute_path = absolute_path;
        a.core
            .load_scripts(&scripts.game_sounds, &scripts.sound_timelines);
        a.set_sound_volume(options.sound_volume as f32 / 10.0);
        a.set_music_volume(options.music_volume as f32 / 10.0);
        a.set_ambient_volume();
        a.set_vehicle_engine_volume(options.vehicle_engine_volume as f32 / 10.0);
        let player = PlayerSounds::new(&mut a);
        AudioHost {
            system: RefCell::new(a),
            player: RefCell::new(player),
            zombies: RefCell::default(),
            ambience: RefCell::default(),
            music_state: Cell::new(None),
            emitters: RefCell::default(),
            mods: RefCell::default(),
        }
    }

    /// SoundManager.Update at `now_ms`
    pub fn update(&self, now_ms: i64, music: &SoundManager, options: &SoundOptions) {
        let mut a = self.system.borrow_mut();
        let mut globals = music_globals(music, options, a.allow_music);
        let mut ambience = self.ambience.borrow_mut();
        let Ambience {
            manager,
            music,
            frame,
            ..
        } = &mut *ambience;
        // without a frame there is no player: the menu's values
        let frame = frame.take();
        if frame.is_some() {
            for (name, value) in music.parameters() {
                if let Some(g) = globals.iter_mut().find(|g| g.0 == name) {
                    g.1 = value;
                }
            }
        }
        a.update(now_ms, &globals, |a| {
            if let Some((values, facts)) = &frame {
                manager.update(a, values, facts);
            }
        });
    }

    /// `IsoPlayer.playSound(file)`: getEmitter().playSound(file)
    pub fn play_player(&self, file: &str) -> i64 {
        self.player
            .borrow()
            .emitter
            .play_sound(&mut self.system.borrow_mut(), file)
    }

    /// `IsoGridSquare.playSound(file)`: a free emitter in the middle of the square
    pub fn play_square(&self, file: &str, (x, y, z): (i32, i32, i32)) -> i64 {
        let mut a = self.system.borrow_mut();
        let id = a.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        let (e, core) = a.emitter(id);
        e.play_sound(core, file)
    }

    pub(super) fn emitter_object(&self, id: EmitterId) -> Object {
        ud(self
            .emitters
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| {
                Rc::new(EmitterObject {
                    id,
                    class: class_named(EMITTER),
                })
            })
            .clone())
    }
}

/// An FMODSoundEmitter, or the FMODAudio around one.
struct EmitterObject {
    id: EmitterId,
    class: &'static JavaClass,
}

impl Userdata for EmitterObject {
    fn class(&self) -> &'static JavaClass {
        self.class
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class.name, self.id)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// SoundManager.instance of a client with sound (None: this state has none, see `exposed_game::sound_manager`).
pub fn sound_manager(s: &Rc<JavaStatics>) -> Option<Object> {
    s.state.audio.borrow().as_ref()?;
    Some(s.singleton("SoundManager with sound", || {
        ud(Rc::new(super::exposer::JavaObject {
            class: class_named(SOUND_MANAGER),
            id: "",
        }))
    }))
}

/// `SoundManager.instance.playUISound(name)` of the engine's own UI code (HUDButton, the loading screen).
pub fn play_ui_sound(s: &JavaStatics, name: &str) -> i64 {
    match s.state.audio.borrow().as_ref() {
        Some(a) => a.system.borrow_mut().play_ui_sound(name),
        None => 0,
    }
}

/// The options SoundManager reads from Core.
pub fn sound_options(s: &JavaStatics) -> Option<SoundOptions> {
    let core: Option<Rc<CoreObject>> = s.state.core.borrow().clone();
    core.map(|c| SoundOptions::from_core(&c.options.borrow()))
}

/// zombie.SoundManager.stopMusic(String)
pub(super) fn stop_music(s: &Rc<JavaStatics>, name: &str) -> Result<(), Fail> {
    if s.state.audio.borrow().is_none() {
        return Ok(());
    }
    host(s)?.system.borrow_mut().stop_music_named(Some(name));
    Ok(())
}

/// zombie.SoundManager.playMusic(name); nothing without sound
pub(super) fn play_music(s: &Rc<JavaStatics>, name: &str) -> Result<(), Fail> {
    if s.state.audio.borrow().is_none() {
        return Ok(());
    }
    let o = sound_options(s).ok_or_else(npe)?;
    host(s)?
        .system
        .borrow_mut()
        .do_music(name, o.music_volume, o.music_library);
    Ok(())
}

fn host(s: &JavaStatics) -> Result<Rc<AudioHost>, Fail> {
    s.state.audio.borrow().clone().ok_or_else(npe)
}

/// A name the sound classes look up: null and "" find no sound.
fn name_arg(cf: &FrameRef, i: i32) -> Result<String, Fail> {
    Ok(string_arg(cf, i)?.unwrap_or_default())
}

/// A long sound handle (a Lua number).
fn handle(cf: &FrameRef, i: i32) -> Result<i64, Fail> {
    match cf.get(i) {
        Object::Number(v) => Ok(v as i64),
        o => Err(type_error("long", &o)),
    }
}

fn ret_handle(cf: &FrameRef, v: i64) -> Ret {
    ret(cf, Object::Number(v as f64))
}

/// The argument count (without the receiver) is one of `counts`.
pub(super) fn want_one_of(n: i32, counts: &[i32]) -> Result<i32, Fail> {
    let got = n - 1;
    if !counts.contains(&got) {
        want_args(n, true, counts[0])?;
    }
    Ok(got)
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        SOUND_MANAGER => manager_method(name),
        CHARACTER_EMITTER | EMITTER => emitter_method(name),
        AUDIO => audio_method(name),
        "zombie.iso.IsoGridSquare" => square_method(name),
        "zombie.iso.IsoWorld" => world_method(name),
        "zombie.characters.IsoPlayer" => player_method(name),
        _ => None,
    }
}

/// The square of a PlayWorldSound call, at argument `i` (nil: null)
fn source(cf: &FrameRef, i: i32) -> Result<Option<(i32, i32, i32)>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.as_any().downcast_ref::<GridSquareObject>() {
            Some(q) => Ok(Some((q.x, q.y, q.z))),
            None => Err(type_error("IsoGridSquare", &cf.get(i))),
        },
        o => Err(type_error("IsoGridSquare", &o)),
    }
}

fn audio_object(id: EmitterId) -> Object {
    ud(Rc::new(EmitterObject {
        id,
        class: class_named(AUDIO),
    }))
}

/// SoundManager.PlayWorldSound and PlayWorldSoundWav: (name, source, pitchVar, radius, maxGain, ignoreOutside),
/// (name, loop, source, pitchVar, radius, maxGain, ignoreOutside) or (name, source, pitchVar, radius, maxGain, choices,
/// ignoreOutside); null for a null source.
fn play_world_sound(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, wav: bool) -> Ret {
    let got = want_one_of(n, &[6, 7])?;
    let name = name_arg(cf, 1)?;
    let looped = matches!(cf.get(2), Object::Boolean(_));
    let at = source(cf, if got == 7 && looped { 3 } else { 2 })?;
    let choices = got == 7 && !looped;
    let host = host(s)?;
    let mut a = host.system.borrow_mut();
    if wav && choices {
        // PlayWorldSoundWav(name, source, pitchVar, radius, maxGain, choices, ignoreOutside) returns nothing; the
        // choice is drawn even without a source
        let choices = int_arg(cf, 6)?;
        match at {
            Some(at) => a.play_world_sound_choice(&name, at, choices),
            None => {
                (a.core.rand)(choices);
            }
        }
        return Ok(0);
    }
    let Some(at) = at else {
        return ret(cf, Object::Nil);
    };
    let id = a.play_world_sound(&name, at);
    drop(a);
    ret(cf, audio_object(id))
}

fn manager_method(name: &str) -> Option<Imp> {
    Some(match name {
        "playUISound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = name_arg(cf, 1)?;
            ret_handle(cf, host(s)?.system.borrow_mut().play_ui_sound(&name))
        },
        // isPlayingUISound(String | long)
        "isPlayingUISound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let h = host(s)?;
            let mut a = h.system.borrow_mut();
            let v = match cf.get(1) {
                Object::Number(inst) => a.is_playing_ui_sound(inst as i64),
                _ => a.is_playing_ui_sound_name(&name_arg(cf, 1)?),
            };
            ret_bool(cf, v)
        },
        "stopUISound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            host(s)?.system.borrow_mut().stop_ui_sound(handle(cf, 1)?);
            Ok(0)
        },
        "getUIEmitter" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let h = host(s)?;
            let id = h.system.borrow_mut().get_ui_emitter();
            ret(cf, h.emitter_object(id))
        },
        "isUiSoundMuted" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, host(s)?.system.borrow().ui_sound_muted)
        },
        "setUiSoundMuted" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            host(s)?.system.borrow_mut().ui_sound_muted = bool_arg(cf, 1)?;
            Ok(0)
        },
        "StopMusic" => |s, _, _, n| {
            want_args(n, true, 0)?;
            host(s)?.system.borrow_mut().stop_music();
            Ok(0)
        },
        "stopMusic" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?;
            host(s)?
                .system
                .borrow_mut()
                .stop_music_named(name.as_deref());
            Ok(0)
        },
        // playMusic(name) and DoMusic(name, loop)
        "playMusic" | "DoMusic" => |s, _, cf, n| {
            want_one_of(n, &[1, 2])?;
            play_music(s, &name_arg(cf, 1)?)?;
            Ok(0)
        },
        "isPlayingMusic" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, host(s)?.system.borrow_mut().is_playing_music())
        },
        "getCurrentMusicName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = host(s)?.system.borrow_mut().get_current_music_name();
            ret_str(cf, v.as_deref())
        },
        "getCurrentMusicLibrary" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = host(s)?.system.borrow_mut().get_current_music_library();
            ret_str(cf, v)
        },
        "getMusicPosition" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, host(s)?.system.borrow_mut().get_music_position())
        },
        "setMusicState" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = super::exposed_methods::string_arg_nn(cf, 1)?;
            // the name as SoundManager knows it
            if SoundManager::default().set_music_state(&name).is_none() {
                let known = ["MainMenu", "Loading", "InGame", "PauseMenu", "Tutorial"];
                host(s)?
                    .music_state
                    .set(known.into_iter().find(|k| *k == name));
            }
            Ok(0)
        },
        "pauseSoundAndMusic" => |s, _, _, n| {
            want_one_of(n, &[0, 1])?;
            host(s)?.system.borrow_mut().pause_sound_and_music();
            Ok(0)
        },
        "resumeSoundAndMusic" => |s, _, _, n| {
            want_args(n, true, 0)?;
            host(s)?.system.borrow_mut().resume_sound_and_music();
            Ok(0)
        },
        // SoundManager.isRemastered: `library == 1 || library == 3 && Rand.Next(2) == 0`
        "isRemastered" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let library = sound_options(s).ok_or_else(npe)?.music_library;
            let h = host(s)?;
            let rand = h.system.borrow().core.rand.clone();
            ret_bool(cf, library == 1 || library == 3 && rand(2) == 0)
        },
        // SoundManager.getAmbientPieces: nothing plays playNightAmbient in 42.23, the list stays empty
        "getAmbientPieces" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            if host(s)?.system.borrow().ambient_piece_count() != 0 {
                return Err(not_ported("SoundManager.getAmbientPieces with a piece"));
            }
            ret(cf, ud(Rc::new(ArrayListObject::default())))
        },
        "PlayWorldSound" => |s, _, cf, n| play_world_sound(s, cf, n, false),
        "PlayWorldSoundWav" => |s, _, cf, n| play_world_sound(s, cf, n, true),
        // PlayWorldSoundImpl(name, loop, sx, sy, sz, pitchVar, radius, maxGain, ignoreOutside)
        "PlayWorldSoundImpl" => |s, _, cf, n| {
            want_args(n, true, 9)?;
            let name = name_arg(cf, 1)?;
            bool_arg(cf, 2)?;
            let at = (int_arg(cf, 3)?, int_arg(cf, 4)?, int_arg(cf, 5)?);
            let id = host(s)?.system.borrow_mut().play_world_sound(&name, at);
            ret(cf, audio_object(id))
        },
        // PlayWorldSoundWavImpl(name, loop, source, pitchVar, radius, maxGain, ignoreOutside)
        "PlayWorldSoundWavImpl" => |s, _, cf, n| {
            want_args(n, true, 7)?;
            let name = name_arg(cf, 1)?;
            let at = source(cf, 3)?.ok_or_else(npe)?;
            let id = host(s)?.system.borrow_mut().play_world_sound(&name, at);
            ret(cf, audio_object(id))
        },
        // PlaySound(name, loop, maxGain); the one with pitchVar returns null
        "PlaySound" => |s, _, cf, n| {
            let got = want_one_of(n, &[3, 4])?;
            let name = name_arg(cf, 1)?;
            if got == 4 {
                return ret(cf, Object::Nil);
            }
            let id = host(s)?.system.borrow_mut().play_sound(&name);
            ret(cf, id.map_or(Object::Nil, audio_object))
        },
        // methods whose original body is `return null`
        "PlaySoundWav" | "PlaySoundEvenSilent" | "PlayMusic" | "PrepareMusic" => {
            |_, _, cf, _| ret(cf, Object::Nil)
        }
        // methods whose original body is empty
        "playAmbient" | "PlayAsMusic" | "FadeOutMusic" | "Purge" | "CacheSound" => {
            |_, _, _, _| Ok(0)
        }
        // isListenerInRange(x, y, range)
        "isListenerInRange" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, r) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            ret_bool(cf, host(s)?.system.borrow().is_listener_in_range(x, y, r))
        },
        "getSoundVolume" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, host(s)?.system.borrow().sound_volume)
        },
        "getMusicVolume" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, host(s)?.system.borrow().music_volume)
        },
        "getAmbientVolume" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, host(s)?.system.borrow().ambient_volume)
        },
        "getVehicleEngineVolume" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, host(s)?.system.borrow().vehicle_engine_volume)
        },
        "setSoundVolume" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            host(s)?.system.borrow_mut().set_sound_volume(v);
            Ok(0)
        },
        "setMusicVolume" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            host(s)?.system.borrow_mut().set_music_volume(v);
            Ok(0)
        },
        "setAmbientVolume" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            float_arg(cf, 1)?;
            host(s)?.system.borrow_mut().set_ambient_volume();
            Ok(0)
        },
        "setVehicleEngineVolume" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            host(s)?.system.borrow_mut().set_vehicle_engine_volume(v);
            Ok(0)
        },
        _ => return None,
    })
}

/// The FMODSoundEmitters behind the receiver, the one that plays its sounds first: `extra`, `vocals` and `footsteps` of
/// a CharacterSoundEmitter, or an FMODSoundEmitter alone.
fn emitters_of(h: &AudioHost, cf: &FrameRef) -> Result<Vec<EmitterId>, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    if let Some(e) = u.as_any().downcast_ref::<EmitterObject>() {
        return Ok(vec![e.id]);
    }
    // the character's: the session has one local player
    super::exposed_character::owner(cf, CHARACTER_EMITTER)?;
    let p = h.player.borrow();
    Ok(vec![p.emitter.extra, p.emitter.vocals, p.emitter.footsteps])
}

/// Runs `f` on each emitter of the receiver.
fn each(
    s: &JavaStatics,
    cf: &FrameRef,
    mut f: impl FnMut(&mut FmodSoundEmitter, &mut SoundCore),
) -> Result<(), Fail> {
    let h = host(s)?;
    let ids = emitters_of(&h, cf)?;
    let mut a = h.system.borrow_mut();
    for id in ids {
        let (e, core) = a.emitter(id);
        f(e, core);
    }
    Ok(())
}

/// Whether `f` holds for one of the receiver's emitters.
fn any(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl Fn(&FmodSoundEmitter, &SoundCore) -> bool,
) -> Result<bool, Fail> {
    let h = host(s)?;
    let ids = emitters_of(&h, cf)?;
    let a = h.system.borrow();
    Ok(ids.into_iter().any(|id| f(a.emitter_ref(id), &a.core)))
}

/// Plays on the receiver's own emitter.
fn play(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&mut FmodSoundEmitter, &mut SoundCore) -> i64,
) -> Ret {
    let h = host(s)?;
    let id = emitters_of(&h, cf)?[0];
    let v = {
        let mut a = h.system.borrow_mut();
        let (e, core) = a.emitter(id);
        f(e, core)
    };
    ret_handle(cf, v)
}

fn emitter_method(name: &str) -> Option<Imp> {
    Some(match name {
        // playSound(file), (file, doWorldSound), (file, proxy | character | square), (file, x, y, z)
        "playSound" | "playSoundImpl" => |s, _, cf, n| {
            let got = want_one_of(n, &[1, 2, 3, 4])?;
            let file = name_arg(cf, 1)?;
            if got == 4 {
                let at = (int_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?);
                return play(s, cf, |e, core| {
                    e.play_sound_at(core, &file, at.0, at.1, at.2)
                });
            }
            if let Object::Userdata(u) = cf.get(2) {
                if let Some(q) = u.as_any().downcast_ref::<GridSquareObject>() {
                    let at = (q.x, q.y, q.z);
                    return play(s, cf, |e, core| e.play_sound_square(core, &file, at));
                }
            }
            play(s, cf, |e, core| e.play_sound(core, &file))
        },
        // CharacterSoundEmitter.playVocals
        "playVocals" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let file = name_arg(cf, 1)?;
            super::exposed_character::owner(cf, CHARACTER_EMITTER)?;
            let h = host(s)?;
            let v = h
                .player
                .borrow()
                .emitter
                .play_vocals(&mut h.system.borrow_mut(), &file);
            ret_handle(cf, v)
        },
        "playFootsteps" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let file = name_arg(cf, 1)?;
            super::exposed_character::owner(cf, CHARACTER_EMITTER)?;
            let h = host(s)?;
            h.player
                .borrow_mut()
                .emitter
                .play_footsteps(&mut h.system.borrow_mut(), &file);
            Ok(0)
        },
        "stopSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| e.stop_sound(core, inst))?;
            ret_int(cf, 0)
        },
        "stopSoundDelayRelease" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| e.stop_sound_delay_release(core, inst))?;
            ret_int(cf, 0)
        },
        "stopSoundLocal" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| e.stop_sound_local(core, inst))?;
            Ok(0)
        },
        "stopOrTriggerSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| e.stop_or_trigger_sound(core, inst))?;
            Ok(0)
        },
        "stopOrTriggerSoundLocal" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| e.stop_or_trigger_sound_local(core, inst))?;
            Ok(0)
        },
        "stopOrTriggerSoundByName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = name_arg(cf, 1)?;
            each(s, cf, |e, core| {
                e.stop_or_trigger_sound_by_name(core, &name)
            })?;
            Ok(0)
        },
        "stopSoundByName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = name_arg(cf, 1)?;
            each(s, cf, |e, core| e.stop_sound_by_name(core, &name))?;
            ret_int(cf, 0)
        },
        "stopAll" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            each(s, cf, |e, core| e.stop_all(core))?;
            Ok(0)
        },
        // isPlaying(long | String)
        "isPlaying" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Number(inst) => any(s, cf, |e, _| e.is_playing(inst as i64))?,
                Object::Nil => false,
                _ => {
                    let alias = name_arg(cf, 1)?;
                    any(s, cf, |e, _| e.is_playing_name(&alias))?
                }
            };
            ret_bool(cf, v)
        },
        "isEmpty" | "isClear" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = !any(s, cf, |e, _| !e.is_empty())?;
            ret_bool(cf, v)
        },
        "hasSoundsToStart" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = any(s, cf, |e, _| e.has_sounds_to_start())?;
            ret_bool(cf, v)
        },
        "setVolume" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (inst, v) = (handle(cf, 1)?, float_arg(cf, 2)?);
            each(s, cf, |e, _| e.set_volume(inst, v))?;
            Ok(0)
        },
        "setPitch" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (inst, v) = (handle(cf, 1)?, float_arg(cf, 2)?);
            each(s, cf, |e, _| e.set_pitch(inst, v))?;
            Ok(0)
        },
        "setVolumeAll" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            each(s, cf, |e, _| e.set_volume_all(v))?;
            Ok(0)
        },
        "setPos" | "set" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
            each(s, cf, |e, _| e.set_pos(x, y, z))?;
            Ok(0)
        },
        "set3D" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (inst, v) = (handle(cf, 1)?, bool_arg(cf, 2)?);
            each(s, cf, |e, core| e.set_3d(core, inst, v))?;
            Ok(0)
        },
        // hasSustainPoints and triggerCue: the first of the emitters that plays the sound
        "hasSustainPoints" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            let v = any(s, cf, |e, core| {
                e.is_playing(inst) && e.has_sustain_points(core, inst)
            })?;
            ret_bool(cf, v)
        },
        "triggerCue" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            each(s, cf, |e, core| {
                if e.is_playing(inst) {
                    e.trigger_cue(core, inst);
                }
            })?;
            Ok(0)
        },
        "setParameterValueByName" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (inst, name, v) = (handle(cf, 1)?, name_arg(cf, 2)?, float_arg(cf, 3)?);
            each(s, cf, |e, core| {
                e.set_parameter_value_by_name(core, inst, &name, v)
            })?;
            Ok(0)
        },
        "isUsingParameter" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (inst, name) = (handle(cf, 1)?, name_arg(cf, 2)?);
            let v = any(s, cf, |e, core| e.is_using_parameter(core, inst, &name))?;
            ret_bool(cf, v)
        },
        "setTimelinePosition" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (inst, name) = (handle(cf, 1)?, name_arg(cf, 2)?);
            each(s, cf, |e, core| e.set_timeline_position(core, inst, &name))?;
            Ok(0)
        },
        "restart" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let inst = handle(cf, 1)?;
            let mut v = false;
            each(s, cf, |e, core| v |= e.restart(core, inst))?;
            ret_bool(cf, v)
        },
        "tick" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            each(s, cf, |e, core| e.tick(core))?;
            Ok(0)
        },
        "updatePositionsOnly" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            each(s, cf, |e, core| e.update_positions_only(core))?;
            Ok(0)
        },
        _ => return None,
    })
}

/// fmod.fmod.FMODAudio
fn audio_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isPlaying" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = any(s, cf, |e, _| !e.is_empty())?;
            ret_bool(cf, v)
        },
        "setVolume" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            each(s, cf, |e, _| e.set_volume_all(v))?;
            Ok(0)
        },
        "stop" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            each(s, cf, |e, core| e.stop_all(core))?;
            Ok(0)
        },
        "start" | "pause" | "setName" => |_, _, _, _| Ok(0),
        "getName" => |_, _, cf, _| ret(cf, Object::Nil),
        _ => return None,
    })
}

/// IsoGridSquare.playSound(file[, doWorldSound]) and playSoundLocal(file); 0 from the DummySoundEmitter without sound
fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "playSound" | "playSoundLocal" => |s, _, cf, n| {
            want_one_of(n, &[1, 2])?;
            let file = name_arg(cf, 1)?;
            let at = super::exposed_player::square_xyz(cf)?;
            let audio = s.state.audio.borrow().clone();
            let v = audio.map_or(0, |a| a.play_square(&file, at));
            ret_handle(cf, v)
        },
        _ => return None,
    })
}

/// The emitter argument of an IsoWorld method (nil: null)
fn emitter_arg(cf: &FrameRef, i: i32) -> Result<Option<EmitterId>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<EmitterObject>() => {
            Ok(u.as_any().downcast_ref::<EmitterObject>().map(|e| e.id))
        }
        o => Err(type_error("BaseSoundEmitter", &o)),
    }
}

fn no_sound(member: &str) -> Fail {
    Fail::Lua(Throwable::runtime(format!(
        "not ported: {member} without sound (DummySoundEmitter)"
    )))
}

fn world_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoWorld.getFreeEmitter() and (x, y, z)
        "getFreeEmitter" => |s, _, cf, n| {
            let got = want_one_of(n, &[0, 3])?;
            let h = host(s).map_err(|_| no_sound("zombie.iso.IsoWorld.getFreeEmitter"))?;
            let id = if got == 3 {
                let (x, y, z) = (float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?);
                h.system.borrow_mut().get_free_emitter_at(x, y, z)
            } else {
                h.system.borrow_mut().get_free_emitter()
            };
            ret(cf, h.emitter_object(id))
        },
        "takeOwnershipOfEmitter" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(id) = emitter_arg(cf, 1)? {
                host(s)?.system.borrow_mut().take_ownership_of_emitter(id);
            }
            Ok(0)
        },
        "returnOwnershipOfEmitter" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(id) = emitter_arg(cf, 1)? {
                host(s)?.system.borrow_mut().return_ownership_of_emitter(id);
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The player's voice prefix (`descriptor.getVoicePrefix()`)
fn voice_prefix(p: &IsoPlayerObject) -> String {
    p.player
        .borrow()
        .character
        .descriptor
        .as_ref()
        .map(|d| d.voice_prefix.clone())
        .unwrap_or_default()
}

fn receiver(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    this::<IsoPlayerObject>(cf)?;
    super::timed_action::character_arg(cf, 0)
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.playSoundLocal(file): getEmitter().playSoundImpl(file, null)
        "playSoundLocal" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::timed_action::play_sound(s, &*receiver(cf)?, name_arg(cf, 1)?)?;
            ret_handle(cf, v)
        },
        // IsoPlayer.playerVoiceSound(suffix) and transmitPlayerVoiceSound (the same in single player); without sound
        // DummyCharacterSoundEmitter.playVocals returns 0
        "playerVoiceSound" | "transmitPlayerVoiceSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (prefix, suffix) = (voice_prefix(&*receiver(cf)?), name_arg(cf, 1)?);
            let v = match s.state.audio.borrow().as_ref() {
                Some(h) => h.player.borrow().player_voice_sound(
                    &mut h.system.borrow_mut(),
                    &prefix,
                    &suffix,
                ),
                None => 0,
            };
            ret_handle(cf, v)
        },
        "stopPlayerVoiceSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (prefix, suffix) = (voice_prefix(&*receiver(cf)?), name_arg(cf, 1)?);
            if let Some(h) = s.state.audio.borrow().as_ref() {
                h.player.borrow().stop_player_voice_sound(
                    &mut h.system.borrow_mut(),
                    &prefix,
                    &suffix,
                );
            }
            ret_int(cf, 0)
        },
        // IsoPlayer.setMeleeHitSurface(String)
        "setMeleeHitSurface" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let material = name_arg(cf, 1)?;
            if let Some(h) = s.state.audio.borrow().as_ref() {
                h.player.borrow_mut().melee_hit_surface =
                    crate::zombie::audio::player_sounds::melee_hit_surface(&material);
            }
            Ok(0)
        },
        // IsoPlayer.isPlayingAttackLoopSound(soundName)
        "isPlayingAttackLoopSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = name_arg(cf, 1)?;
            let v = s.state.audio.borrow().as_ref().is_some_and(|h| {
                h.player
                    .borrow()
                    .attack_loop
                    .is_playing_name(&h.system.borrow(), &name)
            });
            ret_bool(cf, v)
        },
        // IsoPlayer.playRangedWeaponShootSound(soundName): getEmitter().playSoundImpl(soundName, null)
        "playRangedWeaponShootSound" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::timed_action::play_sound(s, &*receiver(cf)?, name_arg(cf, 1)?)?;
            ret_handle(cf, v)
        },
        _ => return None,
    })
}

impl super::client_boot::MenuSession {
    /// Gives the session the client's sound (GameWindow.init without `-nosound`): FMODManager's native calls and the
    /// events and parameters of its banks.
    pub fn attach_audio(
        &mut self,
        fmod: Box<dyn Javafmod>,
        tables: FmodTables,
    ) -> Result<Rc<AudioHost>, String> {
        let statics = &self.lm.statics;
        let client = statics.state.client.borrow().clone();
        let client = client.ok_or("sound: no client startup")?;
        let shared = client.shared.get().ok_or("sound: before initShared")?;
        let options = sound_options(statics).ok_or("sound: no Core")?;
        let (rand, files) = (client.clone(), client.clone());
        let host = Rc::new(AudioHost::new(
            fmod,
            tables,
            &shared.scripts,
            Rc::new(move |n| rand.rand_standard.borrow_mut().next(n)),
            Rc::new(move |f| files.fs.get_absolute_path(f).map(str::to_string)),
            &options,
        ));
        *host.mods.borrow_mut() = client.fs.get_mod_ids().to_vec();
        *statics.state.audio.borrow_mut() = Some(host.clone());
        Ok(host)
    }

    /// The sound of the session before this one (the game went back to the menu): it keeps its emitters and music,
    /// and draws from this session's RNG.
    pub fn adopt_audio(&mut self, host: Rc<AudioHost>) -> Result<(), String> {
        let statics = &self.lm.statics;
        let client = statics.state.client.borrow().clone();
        let client = client.ok_or("sound: no client startup")?;
        let shared = client.shared.get().ok_or("sound: before initShared")?;
        {
            let mut a = host.system.borrow_mut();
            let (rand, files) = (client.clone(), client.clone());
            a.core.rand = Rc::new(move |n| rand.rand_standard.borrow_mut().next(n));
            a.core.absolute_path =
                Rc::new(move |f| files.fs.get_absolute_path(f).map(str::to_string));
            // GameSounds.ScriptsLoaded again, when the scripts are others (mods)
            let mods = client.fs.get_mod_ids();
            let others = host.mods.replace(mods.to_vec()) != mods;
            if others || a.core.sounds.sounds.len() < shared.scripts.game_sounds.sounds.len() {
                a.core
                    .load_scripts(&shared.scripts.game_sounds, &shared.scripts.sound_timelines);
            }
        }
        host.emitters.borrow_mut().clear();
        *statics.state.audio.borrow_mut() = Some(host);
        Ok(())
    }

    /// The session's sound, if it has any.
    pub fn audio(&self) -> Option<Rc<AudioHost>> {
        self.lm.statics.state.audio.borrow().clone()
    }

    /// SoundManager.instance.Update (GameWindow.mainThreadStep, once per frame)
    pub fn update_sound(&mut self) {
        let Some(h) = self.audio() else { return };
        if let Some(state) = h.music_state.take() {
            self.loading.sound.set_music_state(state);
        }
        let Some(options) = sound_options(&self.lm.statics) else {
            return;
        };
        {
            let statics = &self.lm.statics;
            let music = &mut h.ambience.borrow_mut().music;
            let player = self.world_load.player0.as_ref();
            let player = player.filter(|p| !super::ingame_time::is_dead(p));
            let asleep = player.map(|p| p.player.borrow().character.asleep);
            music.wake.calculate_current_value(asleep);
            let intensity = statics.singleton_if_made("zombie.audio.MusicIntensityConfig");
            if let Some(Object::Userdata(u)) = &intensity {
                if let Some(c) = u.as_any().downcast_ref::<MusicIntensityConfigObject>() {
                    music.intensity_config.clone_from(&c.0.borrow().events);
                }
            }
            let threat = statics.singleton_if_made("zombie.audio.MusicThreatConfig");
            if let Some(Object::Userdata(u)) = &threat {
                if let Some(c) = u.as_any().downcast_ref::<MusicThreatConfigObject>() {
                    music.threat_config.clone_from(&c.0.borrow().status_list);
                }
            }
        }
        let now = self.lm.platform.current_time_millis.get();
        h.update(now, &self.loading.sound, &options);
    }

    /// SpeedControls.SetCurrentGameSpeed's calls: `state` is the music state it sets.
    pub(super) fn speed_controls_sound(&mut self, state: &'static str) {
        self.loading.sound.set_music_state(state);
        if let Some(h) = self.audio() {
            let mut a = h.system.borrow_mut();
            if state == "PauseMenu" {
                a.pause_sound_and_music();
            } else {
                a.resume_sound_and_music();
            }
        }
    }

    /// The sound members the states in game call. False: this module does not know `name`, or the session has no sound.
    pub(super) fn ingame_sound(&mut self, name: &str, args: &[&str]) -> bool {
        if let ("BaseSoundManager.setMusicState", Some(state)) = (name, args.first()) {
            self.loading.sound.set_music_state(state);
            return true;
        }
        let Some(h) = self.audio() else { return false };
        match name {
            "BaseSoundManager.resumeSoundAndMusic" => {
                h.system.borrow_mut().resume_sound_and_music();
            }
            // SoundManager.stop; the characters of this world go with their emitters
            "BaseSoundManager.stop" => {
                let mut a = h.system.borrow_mut();
                a.stop();
                let next = PlayerSounds::new(&mut a);
                h.player.replace(next).emitter.dispose(&mut a);
                a.core.players = Default::default();
                let mut w = h.ambience.borrow_mut();
                w.manager.stop_world_ambiance(&mut a);
                w.walls.stop(&mut a);
                w.objects.reset(&mut a);
                w.fires.reset(&mut a);
                w.helicopter.stop(&mut a.core);
                w.flies.reset(&mut a);
                w.splashes = Splashes::default();
                super::animals::voices::reset(&self.lm.statics, &mut a);
                drop((a, w));
                super::item_sounds::reset(&self.lm.statics);
                self.lm.statics.state.fires.4.take();
                h.emitters.borrow_mut().clear();
            }
            "iso.IsoWorld.update" => {
                let now = self.lm.platform.current_time_millis.get();
                h.system.borrow_mut().update_world_emitters(now);
            }
            "inventory.ItemSoundManager.update" => {
                let player = self.world_load.player0.clone();
                if let Err(e) = super::item_sounds::update(&self.lm.statics, player.as_ref()) {
                    self.ingame_errors
                        .insert(format!("ItemSoundManager.update: {e:?}"));
                }
            }
            "audio.LoopedRangedWeaponSounds.update" => h
                .player
                .borrow_mut()
                .attack_loop
                .update(&mut h.system.borrow_mut(), true),
            "GameSounds.fix3DListenerPosition" => {
                let in_menu = args.first() == Some(&"true");
                h.system.borrow_mut().fix_3d_listener_position(in_menu);
            }
            // the world scene calls them with its squares (AudioHost.ambience)
            "audio.FMODAmbientWalls.update" | "audio.ObjectAmbientEmitters.update" => {}
            _ => return false,
        }
        true
    }
}
