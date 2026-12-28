//! fmod.fmod.FMODSoundEmitter: one position in the world and the sounds that play there, with the values the original
//! shares through statics (FMODManager, GameSounds, IsoPlayer.players) in `SoundCore`.
//!
//! Only the single-player paths are ported: `GameClient.client` and `GameServer.server` are false, so `playSound` is
//! `playSoundImpl` and `sendStopSound` does nothing; the `parent` object, which only those paths and the occlusion of
//! `file =` sounds read, is not kept. `GameSoundClip.checkReloaded` (hot reload of scripts) is not ported: a clip is
//! never reloaded here. The reverb and occlusion a `file =` sound gets from the room of the player
//! (`Channel_SetReverbProperties`, `Channel_Set3DOcclusion`) are NOT PORTED: such a sound plays at its place and
//! distance without them (one vanilla sound uses a file; mods do).
use std::collections::HashMap;
use std::rc::Rc;

use crate::fmod::fmod::fmod_manager::{
    FmodManager, FmodStudioEventDescription, FmodStudioParameterDescription,
};
use crate::fmod::javafmod::*;
use crate::java;
use crate::zombie::audio::game_sound::{GameSound, GameSoundClip};
use crate::zombie::core::math::pz_math;
use crate::zombie::game_sounds::GameSounds;
use crate::zombie::scripting::objects::sound_timeline_script::SoundTimelineScript;

/// java.lang.Float.compare(a, b) != 0: every NaN is the same, 0.0 and -0.0 are not
fn float_differs(a: f32, b: f32) -> bool {
    !(a.is_nan() && b.is_nan()) && a.to_bits() != b.to_bits()
}

/// What FMODManager keeps of the banks after `initEvents`, by index.
#[derive(Default)]
pub struct FmodTables {
    pub events: Vec<FmodStudioEventDescription>,
    /// `eventDescriptionMap`: the lower-cased path
    pub event_by_path: HashMap<String, usize>,
    pub parameters: Vec<FmodStudioParameterDescription>,
    pub parameter_by_name: HashMap<String, usize>,
}

impl FmodTables {
    pub fn new(m: FmodManager) -> FmodTables {
        let mut t = FmodTables {
            parameters: m.parameters,
            parameter_by_name: m.parameter_description_map,
            ..Default::default()
        };
        let mut events: Vec<_> = m.event_description_map.into_iter().collect();
        events.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, e) in events {
            t.event_by_path.insert(path, t.events.len());
            t.events.push(e);
        }
        t
    }

    /// FMODManager.getEventDescription
    pub fn event(&self, path: &str) -> Option<usize> {
        self.event_by_path.get(&java::to_lower_case(path)).copied()
    }

    /// FMODManager.getParameterDescription
    pub fn parameter(&self, name: &str) -> Option<usize> {
        self.parameter_by_name.get(name).copied()
    }

    fn named_parameter(&self, ix: usize) -> Named<'_> {
        Named {
            index: ix,
            name: &self.parameters[ix].name,
        }
    }

    pub fn named_event(&self, ix: usize) -> Named<'_> {
        Named {
            index: ix,
            name: &self.events[ix].path,
        }
    }
}

/// zombie.audio.FMODParameter with FMODLocalParameter's instances, or an FMODGlobalParameter. The original asks
/// `calculateCurrentValue` inside `update`; here the owner writes `next` before the update runs.
#[derive(Clone, Debug)]
pub struct FmodParameter {
    pub description: Option<usize>,
    global: bool,
    current_value: f32,
    pub next: f32,
    instances: Vec<i64>,
}

impl FmodParameter {
    /// FMODParameter(String): `currentValue` starts as NaN.
    fn new(description: Option<usize>, global: bool) -> FmodParameter {
        FmodParameter {
            description,
            global,
            current_value: f32::NAN,
            next: 0.0,
            instances: Vec::new(),
        }
    }

    /// FMODParameter.getCurrentValue
    pub fn get_current_value(&self) -> f32 {
        self.current_value
    }

    /// FMODParameter.update, with setCurrentValue of FMODLocalParameter / FMODGlobalParameter
    fn update(&mut self, fmod: &mut dyn Javafmod, tables: &FmodTables) {
        let value = self.next;
        if value != self.current_value {
            self.current_value = value;
            let Some(d) = self.description else { return };
            if self.global {
                fmod.studio_system_set_parameter_by_id(tables.named_parameter(d), value);
                return;
            }
            for &inst in &self.instances {
                fmod.studio_event_instance_set_parameter_by_id(
                    inst,
                    tables.named_parameter(d),
                    value,
                );
            }
        }
    }

    /// FMODLocalParameter.startEventInstance (nothing for a global parameter)
    fn start_event_instance(&mut self, fmod: &mut dyn Javafmod, tables: &FmodTables, inst: i64) {
        if self.global {
            return;
        }
        self.instances.push(inst);
        if let Some(d) = self.description {
            fmod.studio_event_instance_set_parameter_by_id(
                inst,
                tables.named_parameter(d),
                self.current_value,
            );
        }
    }

    /// FMODLocalParameter.stopEventInstance: `TLongArrayList.remove(value)` takes the first one away
    fn stop_event_instance(&mut self, inst: i64) {
        if self.global {
            return;
        }
        if let Some(i) = self.instances.iter().position(|&i| i == inst) {
            self.instances.remove(i);
        }
    }
}

/// An index into `SoundCore::parameters`.
pub type ParameterId = usize;
/// An index into `SoundCore::lists`.
pub type ParameterListId = usize;

/// zombie.audio.FMODParameterList: `parameterList` and `parameterArray` (by `globalIndex`; the last one added wins).
#[derive(Clone, Debug, Default)]
pub struct FmodParameterList {
    pub parameter_list: Vec<ParameterId>,
    parameter_array: HashMap<usize, ParameterId>,
}

/// One of IsoPlayer.players, as far as the sound classes look at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioPlayer {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// getCurrentSquare() != null
    pub has_square: bool,
    /// hasTrait(CharacterTrait.DEAF)
    pub deaf: bool,
    pub dead: bool,
}

/// `sqSound != null && !sqSound.isCouldSee(playerIndex)` of the square at a position.
pub type HiddenFrom = Rc<dyn Fn(usize, f32, f32, f32) -> bool>;

/// ZomboidFileSystem.getAbsolutePath: a game file's place on the disk, if it is there
pub type AbsolutePath = Rc<dyn Fn(&str) -> Option<String>>;

/// The statics the emitters work with.
pub struct SoundCore {
    pub fmod: Box<dyn Javafmod>,
    pub tables: FmodTables,
    /// GameSounds, its clips with their event descriptions
    pub sounds: GameSounds,
    /// ScriptManager.getSoundTimeline
    pub timelines: Vec<SoundTimelineScript>,
    pub parameters: Vec<FmodParameter>,
    pub lists: Vec<FmodParameterList>,
    /// Rand.Next
    pub rand: Rc<dyn Fn(i32) -> i32>,
    /// FMODSoundEmitter.currentTimeMs
    pub current_time_ms: i64,
    /// IsoPlayer.players (the first `num_players` count)
    pub players: [Option<AudioPlayer>; 4],
    pub num_players: usize,
    pub hidden_from: HiddenFrom,
    /// ZomboidFileSystem.getAbsolutePath, None for a file that does not exist
    pub absolute_path: AbsolutePath,
    /// FMODManager.fileToSoundMap
    file_to_sound: HashMap<String, i64>,
    /// What DebugType.Sound warns about
    pub warnings: Vec<String>,
}

impl SoundCore {
    pub fn new(fmod: Box<dyn Javafmod>, tables: FmodTables) -> SoundCore {
        SoundCore {
            fmod,
            tables,
            sounds: GameSounds::default(),
            timelines: Vec::new(),
            parameters: Vec::new(),
            lists: Vec::new(),
            rand: Rc::new(|_| 0),
            current_time_ms: 0,
            players: [None; 4],
            num_players: 1,
            hidden_from: Rc::new(|_, _, _, _| false),
            absolute_path: Rc::new(|_| None),
            file_to_sound: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    /// `new ParameterX()` of an FMODLocalParameter
    pub fn new_local_parameter(&mut self, name: &str) -> ParameterId {
        let d = self.tables.parameter(name);
        self.parameters.push(FmodParameter::new(d, false));
        self.parameters.len() - 1
    }

    /// `new ParameterX()` of an FMODGlobalParameter
    pub fn new_global_parameter(&mut self, name: &str) -> ParameterId {
        let d = self.tables.parameter(name);
        self.parameters.push(FmodParameter::new(d, true));
        self.parameters.len() - 1
    }

    /// `new FMODParameterList()`
    pub fn new_parameter_list(&mut self) -> ParameterListId {
        self.lists.push(FmodParameterList::default());
        self.lists.len() - 1
    }

    /// zombie.audio.FMODParameterList.add
    pub fn list_add(&mut self, list: ParameterListId, parameter: ParameterId) {
        let l = &mut self.lists[list];
        l.parameter_list.push(parameter);
        if let Some(d) = self.parameters[parameter].description {
            l.parameter_array.insert(d, parameter);
        }
    }

    /// zombie.audio.FMODParameterList.update
    pub fn list_update(&mut self, list: ParameterListId) {
        for &p in &self.lists[list].parameter_list {
            self.parameters[p].update(&mut *self.fmod, &self.tables);
        }
    }

    /// zombie.GameSounds.initClipEvents
    pub fn init_clip_events(&mut self, sound: usize) {
        let g = &mut self.sounds.arena[sound];
        for clip in &mut g.clips {
            let Some(event) = clip
                .event
                .as_ref()
                .filter(|_| clip.event_description.is_none())
            else {
                continue;
            };
            clip.event_description = self.tables.event(&format!("event:/{event}"));
            if clip.event_description.is_none() {
                self.warnings.push(format!(
                    "No such FMOD event \"{event}\" for GameSound \"{}\"",
                    g.name.as_deref().unwrap_or("null")
                ));
            }
            clip.event_description_mp = self.tables.event(&format!("event:/Remote/{event}"));
        }
    }

    /// The registry the scripts filled (GameSounds.ScriptsLoaded), with the events of its clips. A second call (the
    /// scripts were read again) keeps the old sound objects for the instances that still play them.
    pub fn load_scripts(&mut self, sounds: &GameSounds, timelines: &[SoundTimelineScript]) {
        let base = self.sounds.arena.len();
        self.sounds.arena.extend(sounds.arena.iter().cloned());
        self.sounds.sounds = sounds.sounds.iter().map(|i| i + base).collect();
        self.sounds.sound_by_name = sounds
            .sound_by_name
            .iter()
            .map(|(n, i)| (n.clone(), i + base))
            .collect();
        self.timelines = timelines.to_vec();
        for i in base..self.sounds.arena.len() {
            self.init_clip_events(i);
        }
    }

    /// zombie.GameSounds.addSound
    pub fn add_sound(&mut self, sound: GameSound) -> Result<usize, String> {
        let ix = self.sounds.add_sound(sound)?;
        self.init_clip_events(ix);
        Ok(ix)
    }

    /// zombie.GameSounds.getSound / getOrCreateSound with an FMODSoundBank: an unknown name becomes an "AUTO" sound
    /// that plays the event of that path, else `media/sound/<name>.ogg` or `.wav`.
    pub fn get_sound(&mut self, name: &str) -> Option<usize> {
        if let Some(&ix) = self.sounds.sound_by_name.get(name) {
            return Some(ix);
        }
        let ix = self.sounds.get_or_create_sound(Some(name))?;
        self.warnings
            .push(format!("no GameSound called \"{name}\", adding a new one"));
        let event = self.tables.event(&format!("event:/{name}"));
        if event.is_some() {
            let mp = self.tables.event(&format!("event:/Remote/{name}"));
            let clip = &mut self.sounds.arena[ix].clips[0];
            clip.event = Some(name.to_string());
            clip.event_description = event;
            clip.event_description_mp = mp;
            return Some(ix);
        }
        let ogg = format!("media/sound/{name}.ogg");
        let wav = format!("media/sound/{name}.wav");
        let path = if (self.absolute_path)(&ogg).is_some() {
            Some(ogg)
        } else if (self.absolute_path)(&wav).is_some() {
            Some(wav)
        } else {
            None
        };
        if let Some(path) = path {
            if self.load_sound(&path, false) != 0 {
                self.sounds.arena[ix].clips[0].file = Some(path);
            }
        }
        if self.sounds.arena[ix].clips[0].file.is_none() {
            self.warnings.push(format!(
                "couldn't find an FMOD event or .ogg or .wav file for sound \"{name}\""
            ));
        }
        Some(ix)
    }

    /// fmod.fmod.FMODManager.loadSound
    pub fn load_sound(&mut self, filename: &str, looped: bool) -> i64 {
        let Some(filename) = (self.absolute_path)(filename) else {
            return 0;
        };
        if let Some(&s) = self.file_to_sound.get(&filename) {
            return s;
        }
        let mode = if looped {
            MODE_3D | MODE_LOOP_NORMAL
        } else {
            MODE_3D
        };
        let s = self.fmod.system_create_sound(&filename, mode);
        self.file_to_sound.insert(filename, s);
        s
    }

    /// zombie.audio.GameSound.getRandomClip: `clips.get(Rand.Next(clips.size()))`
    pub fn random_clip(&mut self, sound: usize) -> Option<ClipRef> {
        let n = self.sounds.arena[sound].clips.len();
        let i = (self.rand)(n as i32);
        (i >= 0 && (i as usize) < n).then_some(ClipRef {
            sound,
            clip: i as usize,
        })
    }

    pub fn clip(&self, c: ClipRef) -> &GameSoundClip {
        &self.sounds.arena[c.sound].clips[c.clip]
    }

    /// zombie.audio.GameSoundClip.getEffectiveVolume (SystemDisabler.getEnableAdvancedSoundOptions is false)
    pub fn effective_volume(&self, c: ClipRef) -> f32 {
        self.clip(c)
            .get_effective_volume(&self.sounds.arena[c.sound], false)
    }

    /// zombie.audio.GameSoundClip.getEventDescription
    fn event_description(
        &self,
        c: ClipRef,
        remote: bool,
    ) -> Option<(usize, &FmodStudioEventDescription)> {
        let clip = self.clip(c);
        let ix = if remote {
            clip.event_description_mp
        } else {
            clip.event_description
        }?;
        Some((ix, &self.tables.events[ix]))
    }

    /// zombie.audio.GameSoundClip.hasSustainPoints
    fn has_sustain_points(&self, c: ClipRef, remote: bool) -> bool {
        self.event_description(c, remote)
            .is_some_and(|(_, e)| e.has_sustain_points)
    }

    /// zombie.audio.GameSoundClip.hasParameter
    fn has_parameter(&self, c: ClipRef, remote: bool, parameter: usize) -> bool {
        self.event_description(c, remote)
            .is_some_and(|(_, e)| e.parameters.contains(&parameter))
    }
}

/// A GameSoundClip object: the clip of a sound in `SoundCore::sounds`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipRef {
    pub sound: usize,
    pub clip: usize,
}

/// FMODSoundEmitter.EventSound's own fields
#[derive(Debug)]
struct EventSound {
    event_instance: i64,
    event_instance_stopped: i64,
    triggered_cue: bool,
    check_time_ms: i64,
}

/// FMODSoundEmitter.FileSound's own fields
#[derive(Debug)]
struct FileSound {
    channel: i64,
    /// -1 until set3D is called
    is_3d: i8,
    lx: f32,
    ly: f32,
}

#[derive(Debug)]
enum Kind {
    Event(EventSound),
    File(FileSound),
}

/// FMODSoundEmitter.Sound
#[derive(Debug)]
struct Sound {
    clip: ClipRef,
    remote: bool,
    name: String,
    volume: f32,
    pitch: f32,
    set_volume: f32,
    set_pos: [f32; 3],
    kind: Kind,
    /// `toStart.contains(this)` during `tick`
    starting: bool,
}

impl Sound {
    fn get_ref(&self) -> i64 {
        match &self.kind {
            Kind::Event(e) => e.event_instance,
            Kind::File(f) => f.channel,
        }
    }

    /// Sound.getVolume
    fn get_volume(&self, core: &SoundCore) -> f32 {
        self.volume * core.effective_volume(self.clip)
    }

    /// EventSound.setParameterValue (nothing for a FileSound)
    fn set_parameter_value(&self, core: &mut SoundCore, parameter: usize, value: f32) {
        if let Kind::Event(e) = &self.kind {
            if e.event_instance != 0 {
                core.fmod.studio_event_instance_set_parameter_by_id(
                    e.event_instance,
                    core.tables.named_parameter(parameter),
                    value,
                );
            }
        }
    }

    /// EventSound.triggerCue (nothing for a FileSound)
    fn trigger_cue(&mut self, core: &mut SoundCore) {
        let sustain = core.has_sustain_points(self.clip, self.remote);
        if let Kind::Event(e) = &mut self.kind {
            if e.event_instance != 0 && sustain {
                core.fmod.studio_event_instance_key_off(e.event_instance);
                e.triggered_cue = true;
                e.check_time_ms = core.current_time_ms;
            }
        }
    }

    fn is_triggered_cue(&self) -> bool {
        matches!(&self.kind, Kind::Event(e) if e.triggered_cue)
    }

    /// EventSound.setTimelinePosition
    fn set_timeline_position(&self, core: &mut SoundCore, position_name: &str) {
        let Kind::Event(e) = &self.kind else { return };
        if e.event_instance == 0 {
            return;
        }
        let Some(event) = &core.clip(self.clip).event else {
            return;
        };
        let position = core
            .timelines
            .iter()
            .find(|t| t.event_name.as_deref() == Some(event.as_str()))
            .map(|t| t.get_position(position_name));
        if let Some(position) = position.filter(|&p| p != -1) {
            core.fmod
                .studio_event_instance_set_timeline_position(e.event_instance, position);
        }
    }

    /// Sound.set3D (nothing for an EventSound)
    fn set_3d(&mut self, core: &mut SoundCore, pos: [f32; 3], is_3d: bool) {
        if let Kind::File(f) = &mut self.kind {
            if f.is_3d != is_3d as i8 {
                core.fmod
                    .channel_set_mode(f.channel, if is_3d { MODE_3D } else { MODE_2D });
                if is_3d {
                    core.fmod.channel_set_3d_attributes(
                        f.channel,
                        [pos[0], pos[1], pos[2] * 3.0],
                        [0.0; 3],
                    );
                }
                f.is_3d = is_3d as i8;
            }
        }
    }

    /// EventSound.updatePositionOnly / the position part of EventSound.tick
    fn update_event_position(&mut self, core: &mut SoundCore, pos: [f32; 3]) {
        let Kind::Event(e) = &self.kind else { return };
        // Float.compare(a, b) != 0
        let changed = (0..3).any(|i| float_differs(pos[i], self.set_pos[i]));
        if changed {
            self.set_pos = pos;
            core.fmod
                .studio_event_instance_3d(e.event_instance, pos[0], pos[1], pos[2] * 3.0);
        }
    }
}

/// fmod.fmod.FMODSoundEmitter
#[derive(Debug)]
pub struct FmodSoundEmitter {
    to_start: Vec<Sound>,
    instances: Vec<Sound>,
    stopped: Vec<Sound>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    play_remote_events: bool,
    /// ParameterOcclusion
    occlusion: FmodParameter,
    parameters: Vec<ParameterId>,
    /// `parameterUpdater`: the parameter list of the character, vehicle or SoundManager that owns the emitter
    pub parameter_updater: Option<ParameterListId>,
    /// (eventInstance, parameterDescription, value)
    parameter_values: Vec<(i64, usize, f32)>,
}

impl FmodSoundEmitter {
    pub fn new(core: &SoundCore) -> FmodSoundEmitter {
        FmodSoundEmitter {
            to_start: Vec::new(),
            instances: Vec::new(),
            stopped: Vec::new(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            play_remote_events: false,
            occlusion: FmodParameter::new(core.tables.parameter("Occlusion"), false),
            parameters: Vec::new(),
            parameter_updater: None,
            parameter_values: Vec::new(),
        }
    }

    /// FMODSoundEmitter.setPos
    pub fn set_pos(&mut self, x: f32, y: f32, z: f32) {
        self.x = x;
        self.y = y;
        self.z = z;
    }

    fn pos(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    /// Sound.stop
    fn stop(&mut self, core: &mut SoundCore, s: &mut Sound, release_event: bool) {
        let immediate = core.clip(s.clip).is_stop_immediate();
        match &mut s.kind {
            Kind::Event(e) => {
                if e.event_instance != 0 {
                    self.stop_event(core, e.event_instance, s.clip, s.remote);
                    core.fmod
                        .studio_event_instance_stop(e.event_instance, immediate);
                    if release_event {
                        core.fmod.studio_release_event_instance(e.event_instance);
                    }
                    e.event_instance_stopped = e.event_instance;
                    e.event_instance = 0;
                }
            }
            Kind::File(f) => {
                if f.channel != 0 {
                    core.fmod.channel_stop(f.channel);
                    f.channel = 0;
                }
            }
        }
    }

    /// Sound.release: `stop(true, immediate)`; the object goes back to the emitter's pool (dropped here)
    fn release(&mut self, core: &mut SoundCore, mut s: Sound) {
        self.stop(core, &mut s, true);
    }

    /// FMODSoundEmitter.stopSound
    pub fn stop_sound(&mut self, core: &mut SoundCore, sound_ref: i64) {
        self.stop_sound_impl(core, sound_ref, true);
    }

    /// FMODSoundEmitter.stopSoundDelayRelease
    pub fn stop_sound_delay_release(&mut self, core: &mut SoundCore, sound_ref: i64) {
        self.stop_sound_impl(core, sound_ref, false);
    }

    fn release_to_start(&mut self, core: &mut SoundCore, matches: impl Fn(&Sound) -> bool) {
        let mut i = 0;
        while i < self.to_start.len() {
            if matches(&self.to_start[i]) {
                let s = self.to_start.remove(i);
                self.release(core, s);
            } else {
                i += 1;
            }
        }
    }

    fn stop_instances(&mut self, core: &mut SoundCore, matches: impl Fn(&Sound) -> bool) {
        let mut i = 0;
        while i < self.instances.len() {
            if matches(&self.instances[i]) {
                let mut s = self.instances.remove(i);
                self.stop(core, &mut s, true);
                self.release(core, s);
            } else {
                i += 1;
            }
        }
    }

    fn stop_sound_impl(&mut self, core: &mut SoundCore, sound_ref: i64, release_event: bool) {
        self.release_to_start(core, |s| s.get_ref() == sound_ref);
        let mut i = 0;
        while i < self.instances.len() {
            if self.instances[i].get_ref() == sound_ref {
                let mut s = self.instances.remove(i);
                self.stop(core, &mut s, release_event);
                if release_event {
                    self.release(core, s);
                } else {
                    self.stopped.push(s);
                }
            } else {
                i += 1;
            }
        }
    }

    /// FMODSoundEmitter.stopSoundLocal
    pub fn stop_sound_local(&mut self, core: &mut SoundCore, sound_ref: i64) {
        self.release_to_start(core, |s| s.get_ref() == sound_ref);
        self.stop_instances(core, |s| s.get_ref() == sound_ref);
    }

    fn stop_or_trigger_instances(
        &mut self,
        core: &mut SoundCore,
        matches: impl Fn(&Sound) -> bool,
    ) {
        let mut i = 0;
        while i < self.instances.len() {
            let s = &mut self.instances[i];
            if matches(s) {
                if core.has_sustain_points(s.clip, s.remote) {
                    s.trigger_cue(core);
                } else {
                    let mut s = self.instances.remove(i);
                    self.stop(core, &mut s, true);
                    self.release(core, s);
                    continue;
                }
            }
            i += 1;
        }
    }

    /// FMODSoundEmitter.stopOrTriggerSoundLocal
    pub fn stop_or_trigger_sound_local(&mut self, core: &mut SoundCore, sound_ref: i64) {
        self.release_to_start(core, |s| s.get_ref() == sound_ref);
        self.stop_or_trigger_instances(core, |s| s.get_ref() == sound_ref);
    }

    /// FMODSoundEmitter.stopSoundByName
    pub fn stop_sound_by_name(&mut self, core: &mut SoundCore, name: &str) {
        let Some(g) = core.get_sound(name) else {
            return;
        };
        self.release_to_start(core, |s| s.clip.sound == g);
        self.stop_instances(core, |s| s.clip.sound == g);
    }

    /// FMODSoundEmitter.stopOrTriggerSound
    pub fn stop_or_trigger_sound(&mut self, core: &mut SoundCore, handle: i64) {
        if let Some(i) = self.find_to_start(handle) {
            let s = self.to_start.remove(i);
            self.release(core, s);
            return;
        }
        let Some(i) = self.find_instance(handle) else {
            return;
        };
        let progress = core.tables.parameter("ActionProgressPercent");
        let s = &mut self.instances[i];
        if let Some(p) = progress {
            if matches!(s.kind, Kind::Event(_)) && core.has_parameter(s.clip, s.remote, p) {
                s.set_parameter_value(core, p, 100.0);
                if let Kind::Event(e) = &mut s.kind {
                    e.triggered_cue = true;
                    e.check_time_ms = core.current_time_ms;
                }
                return;
            }
        }
        if core.has_sustain_points(s.clip, s.remote) {
            s.trigger_cue(core);
        } else {
            let mut s = self.instances.remove(i);
            self.stop(core, &mut s, true);
            self.release(core, s);
        }
    }

    /// FMODSoundEmitter.stopOrTriggerSoundByName
    pub fn stop_or_trigger_sound_by_name(&mut self, core: &mut SoundCore, name: &str) {
        let Some(g) = core.get_sound(name) else {
            return;
        };
        self.release_to_start(core, |s| s.clip.sound == g);
        self.stop_or_trigger_instances(core, |s| s.clip.sound == g);
    }

    /// FMODSoundEmitter.limitSound
    fn limit_sound(&mut self, core: &mut SoundCore, sound: usize, max_instances: i32) {
        let count = |l: &[Sound]| l.iter().filter(|s| s.clip.sound == sound).count() as i32;
        let mut total = count(&self.to_start) + count(&self.instances);
        if total <= max_instances {
            return;
        }
        let mut i = 0;
        while i < self.to_start.len() {
            if self.to_start[i].clip.sound == sound {
                let s = self.to_start.remove(i);
                self.release(core, s);
                total -= 1;
                if total <= max_instances {
                    return;
                }
            } else {
                i += 1;
            }
        }
        let mut i = 0;
        while i < self.instances.len() {
            let s = &mut self.instances[i];
            if s.clip.sound == sound {
                if core.has_sustain_points(s.clip, s.remote) {
                    if !s.is_triggered_cue() {
                        s.trigger_cue(core);
                    }
                } else {
                    let mut s = self.instances.remove(i);
                    self.stop(core, &mut s, true);
                    self.release(core, s);
                    total -= 1;
                    if total <= max_instances {
                        return;
                    }
                    continue;
                }
            }
            i += 1;
        }
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Sound> {
        self.to_start.iter_mut().chain(self.instances.iter_mut())
    }

    fn all(&self) -> impl Iterator<Item = &Sound> {
        self.to_start.iter().chain(self.instances.iter())
    }

    /// FMODSoundEmitter.setVolume
    pub fn set_volume(&mut self, sound_ref: i64, volume: f32) {
        for s in self.all_mut().filter(|s| s.get_ref() == sound_ref) {
            s.volume = volume;
        }
    }

    /// FMODSoundEmitter.setPitch: every sound of the emitter gets the pitch, whatever the handle
    pub fn set_pitch(&mut self, _sound_ref: i64, pitch: f32) {
        for s in self.all_mut() {
            s.pitch = pitch;
        }
    }

    /// FMODSoundEmitter.hasSustainPoints
    pub fn has_sustain_points(&self, core: &SoundCore, sound_ref: i64) -> bool {
        self.all()
            .find(|s| s.get_ref() == sound_ref)
            .is_some_and(|s| core.has_sustain_points(s.clip, s.remote))
    }

    /// FMODSoundEmitter.triggerCue
    pub fn trigger_cue(&mut self, core: &mut SoundCore, sound_ref: i64) {
        for s in &mut self.instances {
            if s.get_ref() == sound_ref {
                s.trigger_cue(core);
            }
        }
    }

    /// FMODSoundEmitter.setVolumeAll
    pub fn set_volume_all(&mut self, volume: f32) {
        for s in self.all_mut() {
            s.volume = volume;
        }
    }

    /// FMODSoundEmitter.stopAll
    pub fn stop_all(&mut self, core: &mut SoundCore) {
        for s in std::mem::take(&mut self.to_start) {
            self.release(core, s);
        }
        for mut s in std::mem::take(&mut self.instances) {
            self.stop(core, &mut s, true);
            self.release(core, s);
        }
    }

    /// FMODSoundEmitter.playSound(file) / playSoundImpl(file, parent) / playSoundLooped / playAmbientSound: 0 when
    /// nothing plays
    pub fn play_sound(&mut self, core: &mut SoundCore, file: &str) -> i64 {
        let Some(g) = core.get_sound(file) else {
            return 0;
        };
        match core.random_clip(g) {
            Some(clip) => self.play_clip(core, clip),
            None => 0,
        }
    }

    /// FMODSoundEmitter.playSound(file, x, y, z)
    pub fn play_sound_at(
        &mut self,
        core: &mut SoundCore,
        file: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> i64 {
        self.set_pos(x as f32, y as f32, z as f32);
        self.play_sound(core, file)
    }

    /// FMODSoundEmitter.playSound(file, square)
    pub fn play_sound_square(
        &mut self,
        core: &mut SoundCore,
        file: &str,
        (x, y, z): (i32, i32, i32),
    ) -> i64 {
        self.set_pos(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        self.play_sound(core, file)
    }

    /// FMODSoundEmitter.playSoundImpl(file, square): half a floor higher than playSound(file, square)
    pub fn play_sound_impl_square(
        &mut self,
        core: &mut SoundCore,
        file: &str,
        (x, y, z): (i32, i32, i32),
    ) -> i64 {
        self.set_pos(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5);
        self.play_sound(core, file)
    }

    /// FMODSoundEmitter.playClip
    pub fn play_clip(&mut self, core: &mut SoundCore, clip: ClipRef) -> i64 {
        self.add_sound(core, clip, 1.0)
    }

    /// FMODSoundEmitter.set3D
    pub fn set_3d(&mut self, core: &mut SoundCore, sound_ref: i64, is_3d: bool) {
        let pos = self.pos();
        for s in self.all_mut().filter(|s| s.get_ref() == sound_ref) {
            s.set_3d(core, pos, is_3d);
        }
    }

    /// zombie.audio.parameters.ParameterOcclusion.calculateCurrentValue
    fn occlusion_value(&self, core: &SoundCore) -> f32 {
        let mut occlusion = 1.0f32;
        for (i, p) in core.players.iter().enumerate() {
            let value = match p {
                None => 1.0,
                Some(p) if p.has_square && (core.hidden_from)(i, self.x, self.y, self.z) => 1.0,
                Some(_) => 0.0,
            };
            occlusion = pz_math::min(occlusion, value);
        }
        (occlusion * 1000.0) as i32 as f32 / 1000.0
    }

    /// FMODSoundEmitter.tick
    pub fn tick(&mut self, core: &mut SoundCore) {
        if !self.is_empty() {
            self.occlusion.next = self.occlusion_value(core);
            self.occlusion.update(&mut *core.fmod, &core.tables);
            for &p in &self.parameters {
                core.parameters[p].update(&mut *core.fmod, &core.tables);
            }
        }
        for mut s in std::mem::take(&mut self.to_start) {
            s.starting = true;
            self.instances.push(s);
        }
        let mut kept = Vec::with_capacity(self.instances.len());
        for mut s in std::mem::take(&mut self.instances) {
            let is_starting = std::mem::take(&mut s.starting);
            let ended = match s.kind {
                Kind::Event(_) => self.tick_event(core, &mut s, is_starting),
                Kind::File(_) => self.tick_file(core, &mut s, is_starting),
            };
            if ended {
                self.release(core, s);
            } else {
                kept.push(s);
            }
        }
        self.instances = kept;
        // EventSound.tickWhileStopped; a FileSound ends at once
        self.stopped.retain_mut(|s| match &mut s.kind {
            Kind::Event(e) => {
                let state = core
                    .fmod
                    .studio_get_playback_state(e.event_instance_stopped);
                if state == PLAYBACK_STOPPED {
                    core.fmod
                        .studio_release_event_instance(e.event_instance_stopped);
                    e.event_instance_stopped = 0;
                }
                state != PLAYBACK_STOPPED
            }
            Kind::File(_) => false,
        });
    }

    /// EventSound.tick: true when the event ended
    fn tick_event(&mut self, core: &mut SoundCore, s: &mut Sound, is_starting: bool) -> bool {
        let Kind::Event(e) = &mut s.kind else {
            return true;
        };
        let inst = e.event_instance;
        if !is_starting {
            let state = core.fmod.studio_get_playback_state(inst);
            if state == PLAYBACK_STOPPING {
                return false;
            }
            if state == PLAYBACK_STOPPED {
                core.fmod.studio_release_event_instance(inst);
                self.stop_event(core, inst, s.clip, s.remote);
                e.event_instance = 0;
                return true;
            }
            let now = core.current_time_ms;
            if e.triggered_cue && now - e.check_time_ms > 250 && state == PLAYBACK_SUSTAINING {
                core.fmod.studio_event_instance_key_off(inst);
            }
            let length = core
                .event_description(s.clip, s.remote)
                .map_or(0, |(_, d)| d.length as i64);
            if e.triggered_cue && length > 0 && now - e.check_time_ms > 1500 {
                let position = core.fmod.studio_get_timeline_position(inst);
                if position > length + 1000 {
                    core.fmod.studio_event_instance_stop(inst, false);
                }
                e.check_time_ms = now;
            }
        }
        s.update_event_position(core, self.pos());
        let volume = s.get_volume(core);
        if float_differs(volume, s.set_volume) {
            s.set_volume = volume;
            core.fmod.studio_event_instance_set_volume(inst, volume);
        }
        if is_starting {
            self.start_event(core, inst, s.clip, s.remote);
            core.fmod.studio_start_event(inst);
        }
        false
    }

    /// FileSound.tick without the reverb and occlusion part (see the module's note): true when the channel ended
    fn tick_file(&mut self, core: &mut SoundCore, s: &mut Sound, is_starting: bool) -> bool {
        let volume = s.get_volume(core);
        let looped = core.sounds.arena[s.clip.sound].r#loop;
        let is_3d_sound = core.sounds.arena[s.clip.sound].is_3d;
        let (min, max) = {
            let c = core.clip(s.clip);
            (c.distance_min, c.distance_max)
        };
        let [x, y, z] = self.pos();
        let Kind::File(f) = &mut s.kind else {
            return true;
        };
        if is_starting && looped {
            core.fmod.channel_set_mode(f.channel, MODE_LOOP_NORMAL);
        }
        if !is_starting && !core.fmod.channel_is_playing(f.channel) {
            return true;
        }
        if !is_3d_sound || x == 0.0 && y == 0.0 {
            if (x != 0.0 || y != 0.0) && (is_starting || x != f.lx || y != f.ly) && f.is_3d == 1 {
                core.fmod
                    .channel_set_3d_attributes(f.channel, [x, y, z * 3.0], [0.0; 3]);
            }
        } else {
            f.lx = x;
            f.ly = y;
            core.fmod
                .channel_set_3d_attributes(f.channel, [x, y, z * 3.0], [0.0; 3]);
            let mut min_dist = f32::MAX;
            for p in core.players[..core.num_players].iter().flatten() {
                if !p.deaf {
                    let d = crate::zombie::pathfind::path::distance_to_xyz(
                        x,
                        y,
                        z * 3.0,
                        p.x,
                        p.y,
                        p.z * 3.0,
                    );
                    min_dist = pz_math::min(min_dist, d);
                }
            }
            let level = if min_dist >= 2.0 {
                1.0
            } else {
                1.0 - (2.0 - min_dist) / 2.0
            };
            core.fmod.channel_set_3d_level(f.channel, level);
            core.fmod
                .channel_set_3d_min_max_distance(f.channel, min, max);
        }
        core.fmod.channel_set_volume(f.channel, volume);
        core.fmod.channel_set_pitch(f.channel, s.pitch);
        if is_starting {
            core.fmod.channel_set_paused(f.channel, false);
        }
        false
    }

    /// FMODSoundEmitter.updatePositionsOnly
    pub fn update_positions_only(&mut self, core: &mut SoundCore) {
        let pos = self.pos();
        for s in self.instances.iter_mut().chain(&mut self.stopped) {
            let is_3d_sound = core.sounds.arena[s.clip.sound].is_3d;
            if let Kind::File(f) = &mut s.kind {
                let [x, y, z] = pos;
                let moved = x != f.lx || y != f.ly;
                if !is_3d_sound || x == 0.0 && y == 0.0 {
                    if !((x != 0.0 || y != 0.0) && moved && f.is_3d == 1) {
                        continue;
                    }
                } else {
                    f.lx = x;
                    f.ly = y;
                }
                core.fmod
                    .channel_set_3d_attributes(f.channel, [x, y, z * 3.0], [0.0; 3]);
            } else {
                s.update_event_position(core, pos);
            }
        }
    }

    /// FMODSoundEmitter.hasSoundsToStart
    pub fn has_sounds_to_start(&self) -> bool {
        !self.to_start.is_empty()
    }

    /// FMODSoundEmitter.isEmpty
    pub fn is_empty(&self) -> bool {
        self.to_start.is_empty() && self.instances.is_empty() && self.stopped.is_empty()
    }

    /// FMODSoundEmitter.isPlaying(long)
    pub fn is_playing(&self, sound_ref: i64) -> bool {
        self.all().any(|s| s.get_ref() == sound_ref)
    }

    /// FMODSoundEmitter.isPlaying(String)
    pub fn is_playing_name(&self, alias: &str) -> bool {
        self.all().any(|s| s.name == alias)
    }

    /// FMODSoundEmitter.restart
    pub fn restart(&mut self, core: &mut SoundCore, handle: i64) -> bool {
        if self.find_to_start(handle).is_some() {
            return true;
        }
        let Some(i) = self.find_instance(handle) else {
            return false;
        };
        match &self.instances[i].kind {
            Kind::Event(e) if e.event_instance != 0 => {
                core.fmod.studio_start_event(e.event_instance);
                true
            }
            _ => false,
        }
    }

    /// FMODSoundEmitter.setPlayRemoteEvents
    pub fn set_play_remote_events(&mut self, remote: bool) {
        self.play_remote_events = remote;
    }

    fn find_instance(&self, sound_ref: i64) -> Option<usize> {
        self.instances.iter().position(|s| s.get_ref() == sound_ref)
    }

    fn find_to_start(&self, sound_ref: i64) -> Option<usize> {
        self.to_start.iter().position(|s| s.get_ref() == sound_ref)
    }

    fn find_stopped(&self, sound_ref: i64) -> bool {
        self.stopped
            .iter()
            .any(|s| matches!(&s.kind, Kind::Event(e) if e.event_instance_stopped == sound_ref))
    }

    fn find_parameter_value(&self, sound_ref: i64, parameter: usize) -> Option<usize> {
        self.parameter_values
            .iter()
            .position(|v| v.0 == sound_ref && v.1 == parameter)
    }

    /// FMODSoundEmitter.addParameter
    pub fn add_parameter(&mut self, parameter: ParameterId) {
        self.parameters.push(parameter);
    }

    /// FMODSoundEmitter.setParameterValue
    pub fn set_parameter_value(
        &mut self,
        core: &mut SoundCore,
        sound_ref: i64,
        parameter: Option<usize>,
        value: f32,
    ) {
        let Some(parameter) = parameter.filter(|_| sound_ref != 0) else {
            return;
        };
        if let Some(i) = self.find_instance(sound_ref) {
            self.instances[i].set_parameter_value(core, parameter, value);
        } else if let Some(i) = self.find_parameter_value(sound_ref, parameter) {
            self.parameter_values[i].2 = value;
        } else if self.find_stopped(sound_ref) {
            core.fmod.studio_event_instance_set_parameter_by_id(
                sound_ref,
                core.tables.named_parameter(parameter),
                value,
            );
        } else if self.find_to_start(sound_ref).is_some() {
            self.parameter_values.push((sound_ref, parameter, value));
        }
    }

    /// FMODSoundEmitter.setParameterValueByName
    pub fn set_parameter_value_by_name(
        &mut self,
        core: &mut SoundCore,
        sound_ref: i64,
        name: &str,
        value: f32,
    ) {
        let p = core.tables.parameter(name);
        self.set_parameter_value(core, sound_ref, p, value);
    }

    /// FMODSoundEmitter.isUsingParameter
    pub fn is_using_parameter(&self, core: &SoundCore, handle: i64, name: &str) -> bool {
        let Some(p) = core.tables.parameter(name) else {
            return false;
        };
        self.all()
            .find(|s| s.get_ref() == handle)
            .is_some_and(|s| core.has_parameter(s.clip, s.remote, p))
    }

    /// FMODSoundEmitter.setTimelinePosition
    pub fn set_timeline_position(&mut self, core: &mut SoundCore, sound_ref: i64, name: &str) {
        if sound_ref != 0 {
            if let Some(i) = self.find_to_start(sound_ref) {
                self.to_start[i].set_timeline_position(core, name);
            }
        }
    }

    /// FMODSoundEmitter.clearParameters (the occlusion's FMODParameter.currentValue stays, as in the original:
    /// `resetToDefault` sets the private field of ParameterOcclusion that hides it)
    pub fn clear_parameters(&mut self) {
        self.parameters.clear();
        self.parameter_values.clear();
    }

    /// FMODSoundEmitter.startEvent, then the updater's (the same loop in SoundManager and IsoGameCharacter)
    fn start_event(&mut self, core: &mut SoundCore, inst: i64, clip: ClipRef, remote: bool) {
        let SoundCore {
            fmod,
            tables,
            sounds,
            parameters,
            lists,
            ..
        } = core;
        let c = &sounds.arena[clip.sound].clips[clip.clip];
        let ix = if remote {
            c.event_description_mp
        } else {
            c.event_description
        };
        let Some(ix) = ix else { return };
        let mut unset = Vec::new();
        for &p in &tables.events[ix].parameters {
            if let Some(i) = self.find_parameter_value(inst, p) {
                fmod.studio_event_instance_set_parameter_by_id(
                    inst,
                    tables.named_parameter(p),
                    self.parameter_values[i].2,
                );
            } else if self.occlusion.description == Some(p) {
                self.occlusion
                    .start_event_instance(&mut **fmod, tables, inst);
            } else if let Some(&own) = self
                .parameters
                .iter()
                .find(|&&own| parameters[own].description == Some(p))
            {
                parameters[own].start_event_instance(&mut **fmod, tables, inst);
            } else {
                unset.push(p);
            }
        }
        if let Some(list) = self.parameter_updater {
            for p in unset {
                if let Some(&own) = lists[list].parameter_array.get(&p) {
                    parameters[own].start_event_instance(&mut **fmod, tables, inst);
                }
            }
        }
    }

    /// FMODSoundEmitter.stopEvent, then the updater's
    fn stop_event(&mut self, core: &mut SoundCore, inst: i64, clip: ClipRef, remote: bool) {
        let c = core.clip(clip);
        let ix = if remote {
            c.event_description_mp
        } else {
            c.event_description
        };
        let Some(ix) = ix else { return };
        for k in 0..core.tables.events[ix].parameters.len() {
            let p = core.tables.events[ix].parameters[k];
            if let Some(i) = self.find_parameter_value(inst, p) {
                self.parameter_values.remove(i);
            } else if self.occlusion.description == Some(p) {
                self.occlusion.stop_event_instance(inst);
            } else {
                let own = self
                    .parameters
                    .iter()
                    .find(|&&own| core.parameters[own].description == Some(p))
                    .or_else(|| {
                        self.parameter_updater
                            .and_then(|l| core.lists[l].parameter_array.get(&p))
                    });
                if let Some(&own) = own {
                    core.parameters[own].stop_event_instance(inst);
                }
            }
        }
    }

    /// FMODSoundEmitter.addSound: the handle of the new sound, 0 for none
    fn add_sound(&mut self, core: &mut SoundCore, clip: ClipRef, volume: f32) -> i64 {
        let max = core.sounds.arena[clip.sound].max_instances_per_emitter;
        if max > 0 {
            self.limit_sound(core, clip.sound, max - 1);
        }
        let c = core.clip(clip).clone();
        let is_set = |s: &Option<String>| s.as_ref().is_some_and(|s| !s.is_empty());
        let mut remote = false;
        let kind;
        if is_set(&c.event) {
            let Some(mut event) = c.event_description else {
                return 0;
            };
            if let Some(mp) = c.event_description_mp.filter(|_| self.play_remote_events) {
                event = mp;
                remote = true;
            }
            let inst = core
                .fmod
                .studio_system_create_event_instance(core.tables.named_event(event));
            if inst <= 0 {
                return 0;
            }
            if c.has_min_distance() {
                core.fmod.studio_event_instance_set_property(
                    inst,
                    PROPERTY_MINIMUM_DISTANCE,
                    c.distance_min,
                );
            }
            if c.has_max_distance() {
                core.fmod.studio_event_instance_set_property(
                    inst,
                    PROPERTY_MAXIMUM_DISTANCE,
                    c.distance_max,
                );
            }
            kind = Kind::Event(EventSound {
                event_instance: inst,
                event_instance_stopped: 0,
                triggered_cue: false,
                check_time_ms: 0,
            });
        } else if let Some(file) = c.file.as_deref().filter(|f| !f.is_empty()) {
            let sound = core.load_sound(file, false);
            if sound == 0 {
                return 0;
            }
            let channel = core.fmod.system_play_sound(sound, true);
            core.fmod.channel_set_volume(channel, 0.0);
            core.fmod.channel_set_priority(channel, 9 - c.priority);
            core.fmod.channel_set_non_bank_group(channel);
            if c.distance_max == 0.0 || self.x == 0.0 && self.y == 0.0 {
                core.fmod.channel_set_mode(channel, MODE_2D);
            }
            kind = Kind::File(FileSound {
                channel,
                is_3d: -1,
                lx: 0.0,
                ly: 0.0,
            });
        } else {
            return 0;
        }
        let s = Sound {
            clip,
            remote,
            name: core.sounds.arena[clip.sound]
                .name
                .clone()
                .unwrap_or_default(),
            volume,
            pitch: c.pitch,
            set_volume: 1.0,
            set_pos: [0.0; 3],
            kind,
            starting: false,
        };
        let r = s.get_ref();
        self.to_start.push(s);
        r
    }
}
