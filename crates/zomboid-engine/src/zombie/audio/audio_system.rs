//! The sound system of a client with sound: zombie.SoundManager (UI sounds, music, ambient pieces, volumes, pause),
//! zombie.iso.IsoWorld's emitter pool, zombie.characters.CharacterSoundEmitter and zombie.GameSounds' preview, over the
//! emitters of `fmod::fmod::fmod_sound_emitter`. One `AudioSystem` holds what the original keeps in the statics of
//! those classes; a client without one (`Core.soundDisabled`) uses the Dummy classes, as in the original.
//!
//! Emitters are handles (`EmitterId`) into the system. Not ported: `gatherInGameEventInstances` (dead code in the
//! original), `dumpEventInstancesToTextFile` and `debugScriptSounds` (debug), and the timeline callbacks of
//! `MusicCombined` ("Lightning" lights up the main menu) and of the power cut.
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::fmod::fmod::fmod_sound_emitter::{
    ClipRef, FmodSoundEmitter, FmodTables, ParameterId, ParameterListId, SoundCore,
};
use crate::fmod::javafmod::*;
use crate::zombie::audio::sound_manager::MUSIC_COMBINED;

/// A BaseSoundEmitter object
pub type EmitterId = usize;
/// The `emitter` field of the IsoObject that owns a pooled emitter: IsoWorld empties it when the emitter ends.
pub type EmitterOwner = Rc<Cell<Option<EmitterId>>>;

/// zombie.SoundManager.Music, and the shared part of GameSounds' preview sounds
#[derive(Default)]
struct Music {
    clip: Option<ClipRef>,
    instance: i64,
    channel: i64,
    effective_volume: f32,
}

/// zombie.SoundManager.AmbientSoundEffect
struct AmbientSoundEffect {
    name: String,
    event_instance: i64,
    gain: f32,
    clip: Option<ClipRef>,
    effective_volume: f32,
}

/// zombie.SoundManager.ImpactSound
struct ImpactSound {
    name: String,
    at: (i32, i32, i32),
    start_time_ms: i64,
}

/// zombie.characters.CharacterSoundEmitter
#[derive(Debug)]
pub struct CharacterSoundEmitter {
    pub vocals: EmitterId,
    pub footsteps: EmitterId,
    pub extra: EmitterId,
    footstep1: i64,
    footstep2: i64,
    /// the character's getFMODParameters()
    pub parameters: ParameterListId,
}

pub struct AudioSystem {
    pub core: SoundCore,
    emitters: Vec<FmodSoundEmitter>,
    /// ids of emitters whose owner object is gone
    dropped: Vec<EmitterId>,
    /// SoundManager.emitters
    registered: Vec<bool>,

    // SoundManager
    pub sound_volume: f32,
    pub music_volume: f32,
    pub ambient_volume: f32,
    pub vehicle_engine_volume: f32,
    initialized: bool,
    music_parameters: Vec<ParameterId>,
    music_list: Option<ParameterListId>,
    music_emitter: Option<EmitterId>,
    music_combined_event: i64,
    ui_emitter: Option<EmitterId>,
    pub ui_sound_muted: bool,
    music: Music,
    current_music_name: Option<String>,
    current_music_library: &'static str,
    /// BaseSoundManager.allowMusic
    pub allow_music: bool,
    ambient_pieces: Vec<usize>,
    /// the static `ambientSoundEffects`
    ambient_sound_effects: Vec<AmbientSoundEffect>,
    impact_sounds: Vec<ImpactSound>,
    /// GameSounds.soundIsPaused
    pub sound_is_paused: bool,
    preview: Music,

    // FMODManager.tick
    num_listeners: i32,
    reverb_preset: [i32; 3],

    // IsoWorld
    free_emitters: std::collections::VecDeque<EmitterId>,
    current_emitters: Vec<EmitterId>,
    emitter_owners: HashMap<EmitterId, EmitterOwner>,
    emitter_update_ms: i64,
    /// IsoWorld.emitterUpdate
    pub emitter_update: bool,
}

impl AudioSystem {
    pub fn new(fmod: Box<dyn Javafmod>, tables: FmodTables) -> AudioSystem {
        AudioSystem {
            core: SoundCore::new(fmod, tables),
            emitters: Vec::new(),
            dropped: Vec::new(),
            registered: Vec::new(),
            sound_volume: 0.8,
            music_volume: 0.36,
            ambient_volume: 0.8,
            vehicle_engine_volume: 0.5,
            initialized: false,
            music_parameters: Vec::new(),
            music_list: None,
            music_emitter: None,
            music_combined_event: 0,
            ui_emitter: None,
            ui_sound_muted: false,
            music: Music::default(),
            current_music_name: None,
            current_music_library: "",
            allow_music: true,
            ambient_pieces: Vec::new(),
            ambient_sound_effects: Vec::new(),
            impact_sounds: Vec::new(),
            sound_is_paused: false,
            preview: Music::default(),
            num_listeners: 1,
            reverb_preset: [-1; 3],
            free_emitters: Default::default(),
            current_emitters: Vec::new(),
            emitter_owners: HashMap::new(),
            emitter_update_ms: 0,
            emitter_update: false,
        }
    }

    // ---- emitters ----

    /// `new FMODSoundEmitter()`: registers itself with the SoundManager
    pub fn new_emitter(&mut self) -> EmitterId {
        let e = FmodSoundEmitter::new(&self.core);
        if let Some(id) = self.dropped.pop() {
            self.emitters[id] = e;
            self.registered[id] = true;
            return id;
        }
        self.emitters.push(e);
        self.registered.push(true);
        self.emitters.len() - 1
    }

    /// The owner object of an emitter is gone (the garbage collector's work in the original): its sounds stop and the
    /// handle is used again.
    pub fn drop_emitter(&mut self, id: EmitterId) {
        self.emitters[id].stop_all(&mut self.core);
        self.registered[id] = false;
        self.dropped.push(id);
    }

    /// The emitter and the statics its methods need.
    pub fn emitter(&mut self, id: EmitterId) -> (&mut FmodSoundEmitter, &mut SoundCore) {
        (&mut self.emitters[id], &mut self.core)
    }

    pub fn emitter_ref(&self, id: EmitterId) -> &FmodSoundEmitter {
        &self.emitters[id]
    }

    /// SoundManager.registerEmitter
    pub fn register_emitter(&mut self, id: EmitterId) {
        self.registered[id] = true;
    }

    /// SoundManager.unregisterEmitter
    pub fn unregister_emitter(&mut self, id: EmitterId) {
        self.registered[id] = false;
    }

    // ---- IsoWorld ----

    /// IsoWorld.getFreeEmitter()
    pub fn get_free_emitter(&mut self) -> EmitterId {
        let e = match self.free_emitters.pop_front() {
            Some(e) => e,
            None => self.new_emitter(),
        };
        self.emitters[e].set_play_remote_events(false);
        self.current_emitters.push(e);
        e
    }

    /// IsoWorld.getFreeEmitter(x, y, z)
    pub fn get_free_emitter_at(&mut self, x: f32, y: f32, z: f32) -> EmitterId {
        let e = self.get_free_emitter();
        self.emitters[e].set_pos(x, y, z);
        e
    }

    /// IsoWorld.takeOwnershipOfEmitter
    pub fn take_ownership_of_emitter(&mut self, id: EmitterId) {
        if let Some(i) = self.current_emitters.iter().position(|&e| e == id) {
            self.current_emitters.remove(i);
        }
    }

    /// IsoWorld.setEmitterOwner
    pub fn set_emitter_owner(&mut self, id: EmitterId, owner: &EmitterOwner) {
        self.emitter_owners
            .entry(id)
            .or_insert_with(|| owner.clone());
    }

    /// IsoWorld.returnOwnershipOfEmitter
    pub fn return_ownership_of_emitter(&mut self, id: EmitterId) {
        if self.current_emitters.contains(&id) || self.free_emitters.contains(&id) {
            return;
        }
        if self.emitters[id].is_empty() {
            self.emitters[id].clear_parameters();
            self.free_emitters.push_back(id);
        } else {
            self.current_emitters.push(id);
        }
    }

    /// The emitter part of IsoWorld.updateInternal, with `System.currentTimeMillis()`
    pub fn update_world_emitters(&mut self, now_ms: i64) {
        self.emitter_update = now_ms - self.emitter_update_ms >= 30;
        if self.emitter_update {
            self.emitter_update_ms = now_ms;
        }
        let mut n = 0;
        while n < self.current_emitters.len() {
            let id = self.current_emitters[n];
            let e = &mut self.emitters[id];
            if self.emitter_update || e.has_sounds_to_start() {
                e.tick(&mut self.core);
            }
            if e.is_empty() {
                e.clear_parameters();
                self.current_emitters.remove(n);
                self.free_emitters.push_front(id);
                if let Some(owner) = self.emitter_owners.remove(&id) {
                    if owner.get() == Some(id) {
                        owner.set(None);
                    }
                }
            } else {
                n += 1;
            }
        }
    }

    // ---- SoundManager ----

    /// SoundManager.getUIEmitter (and its creation in `Update`)
    pub fn get_ui_emitter(&mut self) -> EmitterId {
        match self.ui_emitter {
            Some(e) => e,
            None => {
                let e = self.new_emitter();
                self.ui_emitter = Some(e);
                e
            }
        }
    }

    /// SoundManager.playUISound. PLACEHOLDER: a player who is a zombie (`getReanimatedCorpse`) is not looked at.
    pub fn play_ui_sound(&mut self, name: &str) -> i64 {
        if self.ui_sound_muted {
            return 0;
        }
        let Some(sound) = self.core.get_sound(name) else {
            return 0;
        };
        let Some(clip) = self.core.random_clip(sound) else {
            return 0;
        };
        let ui = self.get_ui_emitter();
        let (e, core) = self.emitter(ui);
        let inst = e.play_clip(core, clip);
        if let Some(p) = core.players[0].filter(|_| inst != 0) {
            e.set_pos(p.x, p.y, p.z);
            e.set_parameter_value_by_name(core, inst, "FootstepMaterial", 2.0);
            e.set_parameter_value_by_name(core, inst, "FootstepMaterial2", 0.0);
            e.set_parameter_value_by_name(core, inst, "Inside", 0.0);
            e.set_parameter_value_by_name(core, inst, "RainIntensity", 0.0);
        }
        e.tick(core);
        core.fmod.system_update();
        inst
    }

    /// SoundManager.isPlayingUISound(String)
    pub fn is_playing_ui_sound_name(&mut self, name: &str) -> bool {
        let ui = self.get_ui_emitter();
        self.emitters[ui].is_playing_name(name)
    }

    /// SoundManager.isPlayingUISound(long)
    pub fn is_playing_ui_sound(&mut self, inst: i64) -> bool {
        let ui = self.get_ui_emitter();
        self.emitters[ui].is_playing(inst)
    }

    /// SoundManager.stopUISound
    pub fn stop_ui_sound(&mut self, inst: i64) {
        let ui = self.get_ui_emitter();
        let (e, core) = self.emitter(ui);
        e.stop_sound(core, inst);
    }

    /// SoundManager.pauseSoundAndMusic (single player: the music plays on in both forms)
    pub fn pause_sound_and_music(&mut self) {
        self.core.fmod.studio_bus_set_paused("bus:/InGame", true);
        self.core.fmod.non_bank_group_set_paused(true);
        self.sound_is_paused = true;
    }

    /// SoundManager.resumeSoundAndMusic
    pub fn resume_sound_and_music(&mut self) {
        self.core.fmod.studio_bus_set_paused("bus:/InGame", false);
        self.core.fmod.non_bank_group_set_paused(false);
        self.sound_is_paused = false;
    }

    /// SoundManager.isListenerInRange
    pub fn is_listener_in_range(&self, x: f32, y: f32, range: f32) -> bool {
        self.core.players[..self.core.num_players]
            .iter()
            .flatten()
            .any(|p| {
                let (dx, dy) = (f64::from(x - p.x), f64::from(y - p.y));
                !p.deaf && ((dx * dx + dy * dy) as f32) < range * range
            })
    }

    /// FMODParameterUtils.getClosestListenerDistanceSquared
    pub fn closest_listener_distance_sq(&self, [x, y, z]: [f32; 3]) -> f32 {
        let players = self.core.players[..self.core.num_players].iter().flatten();
        let far = players.filter(|p| p.has_square && !p.deaf).map(|p| {
            let (dx, dy, dz) = (p.x - x, p.y - y, p.z * 3.0 - z * 3.0);
            dx * dx + dy * dy + dz * dz
        });
        far.fold(f32::MAX, f32::min)
    }

    /// Rand.Next(min, max) for min < max
    fn rand_range(&self, min: i32, max: i32) -> i32 {
        (self.core.rand)(max - min) + min
    }

    /// SoundManager.playNightAmbient
    pub fn play_night_ambient(&mut self, choice: &str) {
        let found = self
            .ambient_sound_effects
            .iter()
            .position(|s| s.name == choice);
        let i = match found {
            Some(i) => i,
            None => {
                let s = self.new_ambient_sound_effect(choice);
                self.ambient_sound_effects.push(s);
                self.ambient_sound_effects.len() - 1
            }
        };
        let volume = self.rand_range(700, 1500) as f32 / 1000.0;
        let s = &mut self.ambient_sound_effects[i];
        // AmbientSoundEffect.setVolume and start
        if let Some(clip) = s.clip.filter(|_| s.event_instance > 0) {
            s.gain = volume;
            s.effective_volume = self.core.effective_volume(clip);
            self.core
                .fmod
                .studio_event_instance_set_volume(s.event_instance, s.gain * s.effective_volume);
            self.core.fmod.studio_start_event(s.event_instance);
        }
        self.ambient_pieces.push(i);
    }

    /// SoundManager.AmbientSoundEffect(String)
    fn new_ambient_sound_effect(&mut self, name: &str) -> AmbientSoundEffect {
        let mut s = AmbientSoundEffect {
            name: name.to_string(),
            event_instance: 0,
            gain: 0.0,
            clip: None,
            effective_volume: 0.0,
        };
        let clip = self
            .core
            .get_sound(name)
            .and_then(|g| self.core.random_clip(g));
        if let Some(clip) = clip {
            let c = self.core.clip(clip);
            if let (Some(_), Some(event)) = (&c.event, c.event_description) {
                s.event_instance = self
                    .core
                    .fmod
                    .studio_system_create_event_instance(self.core.tables.named_event(event));
                if s.event_instance >= 0 {
                    s.clip = Some(clip);
                }
            }
        }
        s
    }

    /// The ambient pieces in SoundManager.Update, with AmbientSoundEffect.isPlaying / stop / update
    fn update_ambient_pieces(&mut self) {
        let players = &self.core.players[..self.core.num_players];
        // IsoPlayer.allPlayersDead
        let all_dead = !players.iter().flatten().any(|p| !p.dead);
        let fmod = &mut self.core.fmod;
        let mut n = 0;
        while n < self.ambient_pieces.len() {
            let inst = self.ambient_sound_effects[self.ambient_pieces[n]].event_instance;
            if all_dead && inst > 0 {
                fmod.studio_event_instance_stop(inst, false);
            }
            let playing = inst > 0
                && matches!(
                    fmod.studio_get_playback_state(inst),
                    PLAYBACK_STARTING | PLAYBACK_PLAYING | PLAYBACK_SUSTAINING
                );
            if !playing {
                if inst > 0 {
                    fmod.studio_event_instance_stop(inst, false);
                }
                // ArrayList.remove(Object) takes the first equal one away
                let piece = self.ambient_pieces[n];
                if let Some(first) = self.ambient_pieces.iter().position(|&p| p == piece) {
                    self.ambient_pieces.remove(first);
                }
            } else {
                // AmbientSoundEffect.update: the user volume of a sound does not change here
                n += 1;
            }
        }
    }

    /// SoundManager.getAmbientPieces().size()
    pub fn ambient_piece_count(&self) -> usize {
        self.ambient_pieces.len()
    }

    /// `SoundManager.instance = new SoundManager()`: the emitters of the old one stay as they are, unregistered
    pub fn restart_sound_manager(&mut self) {
        self.registered.fill(false);
        self.initialized = false;
        self.music_parameters.clear();
        self.music_emitter = None;
        self.music_combined_event = 0;
        self.ui_emitter = None;
        self.ambient_pieces.clear();
    }

    /// SoundManager.isPlayingMusic
    pub fn is_playing_music(&mut self) -> bool {
        let m = &self.music;
        if m.instance != 0 {
            let state = self.core.fmod.studio_get_playback_state(m.instance);
            state != PLAYBACK_STOPPED && state != PLAYBACK_STOPPING
        } else {
            m.channel != 0 && self.core.fmod.channel_is_playing(m.channel)
        }
    }

    /// SoundManager.getMusicPosition (of an event; the position of a `file =` music is not ported: 0)
    pub fn get_music_position(&mut self) -> f32 {
        if self.is_playing_music() && self.music.instance != 0 {
            self.core
                .fmod
                .studio_get_timeline_position(self.music.instance) as f32
        } else {
            0.0
        }
    }

    /// SoundManager.StopMusic
    pub fn stop_music(&mut self) {
        stop_track(&mut *self.core.fmod, &mut self.music);
    }

    /// SoundManager.stopMusic(String): the running music, when the name is blank or its own
    pub fn stop_music_named(&mut self, name: Option<&str>) {
        if self.is_playing_music() {
            let name = name.unwrap_or_default();
            let current = self.get_current_music_name().unwrap_or_default();
            if name.trim().is_empty() || name.eq_ignore_ascii_case(&current) {
                self.stop_music();
            }
        }
    }

    /// SoundManager.getCurrentMusicName
    pub fn get_current_music_name(&mut self) -> Option<String> {
        if self.is_playing_music() {
            self.current_music_name.clone()
        } else {
            None
        }
    }

    /// SoundManager.getCurrentMusicLibrary
    pub fn get_current_music_library(&mut self) -> Option<&'static str> {
        self.is_playing_music()
            .then_some(self.current_music_library)
    }

    /// SoundManager.DoMusic (playMusic), with the options `musicVolume` and `musicLibrary`
    pub fn do_music(&mut self, name: &str, option_music_volume: i32, option_music_library: i32) {
        if !self.allow_music || option_music_volume == 0 {
            return;
        }
        if self.is_playing_music() {
            self.stop_music();
        }
        let clip = self
            .core
            .get_sound(name)
            .and_then(|g| self.core.random_clip(g));
        if let Some(clip) = clip {
            let volume = self.core.effective_volume(clip);
            let c = self.core.clip(clip).clone();
            if c.event.is_some() {
                if let Some(event) = c.event_description {
                    let SoundCore { fmod, tables, .. } = &mut self.core;
                    fmod.studio_load_event_sample_data(tables.named_event(event));
                    let inst = fmod.studio_system_create_event_instance(tables.named_event(event));
                    self.music.instance = inst;
                    self.music.clip = Some(clip);
                    self.music.effective_volume = volume;
                    fmod.studio_event_instance_set_parameter_by_name(inst, "Volume", 10.0);
                    fmod.studio_event_instance_set_volume(inst, volume);
                    fmod.studio_start_event(inst);
                }
            } else if let Some(file) = &c.file {
                let sound = self.core.load_sound(file, false);
                if sound > 0 {
                    let fmod = &mut self.core.fmod;
                    let channel = fmod.system_play_sound(sound, true);
                    self.music.channel = channel;
                    self.music.clip = Some(clip);
                    self.music.effective_volume = volume;
                    fmod.channel_set_volume(channel, volume);
                    fmod.channel_set_pitch(channel, c.pitch);
                    fmod.channel_set_paused(channel, false);
                }
            }
        }
        self.current_music_name = Some(name.to_string());
        self.current_music_library = if option_music_library == 1 {
            "official"
        } else {
            "earlyaccess"
        };
    }

    /// SoundManager.PlaySound(name, loop, maxGain): the emitter of the FMODAudio, None for null
    pub fn play_sound(&mut self, name: &str) -> Option<EmitterId> {
        let id = self.get_free_emitter();
        let (e, core) = self.emitter(id);
        e.set_pos(0.0, 0.0, 0.0);
        (e.play_sound(core, name) != 0).then_some(id)
    }

    /// SoundManager.PlayWorldSoundImpl and PlayWorldSoundWavImpl: the emitter of the FMODAudio
    pub fn play_world_sound(&mut self, name: &str, (x, y, z): (i32, i32, i32)) -> EmitterId {
        let id = self.get_free_emitter_at(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        let (e, core) = self.emitter(id);
        e.play_sound(core, name);
        id
    }

    /// SoundManager.PlayWorldSoundWav(name, source, pitchVar, radius, maxGain, choices, ignoreOutside)
    pub fn play_world_sound_choice(&mut self, name: &str, at: (i32, i32, i32), choices: i32) {
        let choice = (self.core.rand)(choices) + 1;
        self.play_world_sound(&format!("{name}{choice}"), at);
    }

    /// SoundManager.playImpactSound(square, ammoType, materialType) with the label of
    /// ParameterBulletHitSurface.Material; `limit` for shotgun shells, `now_ms` is `System.currentTimeMillis()`
    pub fn play_impact_sound(
        &mut self,
        at: (i32, i32, i32),
        limit: bool,
        material: Option<&str>,
        now_ms: i64,
    ) {
        let Some(material) = material.filter(|m| !m.trim().is_empty()) else {
            return;
        };
        if limit {
            // isPlayingImpactSound
            let mut i = 0;
            while i < self.impact_sounds.len() {
                let s = &self.impact_sounds[i];
                if s.start_time_ms < now_ms - 250 {
                    self.impact_sounds.remove(i);
                } else if s.name.eq_ignore_ascii_case(material)
                    && s.at == at
                    && s.start_time_ms >= now_ms - 100
                {
                    return;
                } else {
                    i += 1;
                }
            }
            self.impact_sounds.push(ImpactSound {
                name: material.to_string(),
                at,
                start_time_ms: now_ms,
            });
        }
        let id = self.get_free_emitter();
        let (e, core) = self.emitter(id);
        let inst = e.play_sound_impl_square(core, "BulletImpact", at);
        let value = bullet_hit_surface(material) as f32;
        e.set_parameter_value_by_name(core, inst, "BulletHitSurface", value);
    }

    /// The setters of SoundManager's volumes (0.0 to 1.0): the VCA of the settings page
    pub fn set_sound_volume(&mut self, volume: f32) {
        self.sound_volume = volume;
        self.core
            .fmod
            .studio_vca_set_volume("vca:/Settings_Sfx", volume);
    }

    /// SoundManager.setAmbientVolume: always 1
    pub fn set_ambient_volume(&mut self) {
        self.ambient_volume = 1.0;
        self.core
            .fmod
            .studio_vca_set_volume("vca:/Settings_Ambience", 1.0);
    }

    /// SoundManager.setMusicVolume
    pub fn set_music_volume(&mut self, volume: f32) {
        self.music_volume = volume;
        self.core
            .fmod
            .studio_vca_set_volume("vca:/Settings_Music", volume);
    }

    /// SoundManager.setVehicleEngineVolume
    pub fn set_vehicle_engine_volume(&mut self, volume: f32) {
        self.vehicle_engine_volume = volume;
        self.core
            .fmod
            .studio_vca_set_volume("vca:/Settings_VehicleEngines", volume);
    }

    /// SoundManager.Update, with `System.currentTimeMillis()` and the values of the global music parameters
    /// (`sound_manager::music_globals`, in the order `Update` adds them). `ambience` is
    /// `AmbientStreamManager.instance.update()`, which runs in the middle.
    pub fn update(
        &mut self,
        now_ms: i64,
        globals: &[(&'static str, f32)],
        ambience: impl FnOnce(&mut AudioSystem),
    ) {
        if !self.initialized {
            self.initialized = true;
            let list = self.core.new_parameter_list();
            let e = self.new_emitter();
            self.unregister_emitter(e);
            self.emitters[e].parameter_updater = Some(list);
            self.music_emitter = Some(e);
            self.music_list = Some(list);
            for (name, _) in globals {
                let p = self.core.new_global_parameter(name);
                self.core.list_add(list, p);
                self.music_parameters.push(p);
            }
            self.get_ui_emitter();
        }
        self.core.current_time_ms = now_ms;
        self.update_music(globals);
        let ui = self.get_ui_emitter();
        let (e, core) = self.emitter(ui);
        e.tick(core);
        if e.is_empty() {
            e.clear_parameters();
        }
        self.update_ambient_pieces();
        ambience(self);
        if !self.allow_music {
            self.stop_music();
        }
        // `if (music.isPlaying()) music.update()`: the user volume of a sound does not change here
        self.is_playing_music();
        self.fmod_manager_tick();
    }

    /// SoundManager.updateMusic (the key that switches the music off is the caller's: `toggle_music`)
    fn update_music(&mut self, globals: &[(&'static str, f32)]) {
        for (&p, (_, v)) in self.music_parameters.iter().zip(globals) {
            self.core.parameters[p].next = *v;
        }
        let (Some(list), Some(id)) = (self.music_list, self.music_emitter) else {
            return;
        };
        self.core.list_update(list);
        let allow = self.allow_music;
        let mut inst = self.music_combined_event;
        let (e, core) = self.emitter(id);
        if !e.is_playing(inst) {
            inst = e.play_sound(core, MUSIC_COMBINED);
        }
        if e.is_playing(inst) {
            e.set_volume(inst, if allow { 1.0 } else { 0.0 });
        }
        e.tick(core);
        self.music_combined_event = inst;
    }

    /// SoundManager.updateMusic's KeybindId.TOGGLE_MUSIC
    pub fn toggle_music(&mut self) {
        self.allow_music = !self.allow_music;
        if !self.allow_music {
            self.stop_music();
        }
    }

    /// fmod.fmod.FMODManager.tick: its test sound flies nowhere (`instances` is empty), but its two draws count
    pub fn fmod_manager_tick(&mut self) {
        (self.core.rand)(100);
        (self.core.rand)(100);
        let n = self.core.players[..self.core.num_players]
            .iter()
            .flatten()
            .count() as i32;
        if n > 0 {
            if n != self.num_listeners {
                self.core.fmod.studio_set_num_listeners(n);
            }
        } else if self.num_listeners != 1 {
            self.core.fmod.studio_set_num_listeners(1);
        }
        self.num_listeners = n;
        // updateReverbPreset
        for i in 0..3 {
            if self.reverb_preset[i] != 0 {
                self.core.fmod.system_set_reverb_default(i as i32, 0);
                self.reverb_preset[i] = 0;
            }
        }
        self.core.fmod.system_update();
    }

    /// fmod.fmod.FMODManager.getNumListeners
    pub fn get_num_listeners(&self) -> i32 {
        self.num_listeners
    }

    /// SoundManager.stop: every registered emitter (a HashSet in the original: here in the order they were made)
    pub fn stop(&mut self) {
        for id in 0..self.emitters.len() {
            if std::mem::take(&mut self.registered[id]) {
                self.emitters[id].stop_all(&mut self.core);
            }
        }
        self.core.fmod.master_channel_group_stop();
    }

    /// fmod.fmod.SoundListener.tick of player `index` (the position of a deaf one is far away)
    pub fn listener_tick(&mut self, index: usize) {
        let Some(p) = self.core.players[index] else {
            return;
        };
        let listener = self.core.players[..index].iter().flatten().count() as i32;
        let (x, y, z) = if p.deaf {
            (-1000.0, -1000.0, 0.0)
        } else {
            (p.x, p.y, p.z)
        };
        // Vector3.normalize of (-1, -1, 0)
        let v = -1.0 / 2.0f64.sqrt() as f32;
        self.core.fmod.studio_listener_3d(
            listener,
            [x, y, z * 3.0],
            [0.0; 3],
            [v, v, 0.0],
            [0.0, 0.0, 1.0],
        );
    }

    /// zombie.GameSounds.fix3DListenerPosition
    pub fn fix_3d_listener_position(&mut self, in_menu: bool) {
        let up = [0.0, 0.0, 1.0];
        if in_menu {
            self.core
                .fmod
                .studio_listener_3d(0, [0.0; 3], [0.0; 3], [0.0, -1.0, 0.0], up);
            return;
        }
        let v = -1.0 / 2.0f64.sqrt() as f32;
        for i in 0..self.core.num_players {
            if let Some(p) = self.core.players[i].filter(|p| !p.deaf) {
                self.core.fmod.studio_listener_3d(
                    i as i32,
                    [p.x, p.y, p.z * 3.0],
                    [0.0; 3],
                    [v, v, 0.0],
                    up,
                );
            }
        }
    }

    // ---- GameSounds' preview (the advanced sound options) ----

    /// zombie.GameSounds.previewSound of a sound with an event (BankPreviewSound) or a file (FilePreviewSound)
    pub fn preview_sound(&mut self, name: &str) {
        if !self.core.sounds.is_known_sound(Some(name)) {
            return;
        }
        let clip = self
            .core
            .get_sound(name)
            .and_then(|g| self.core.random_clip(g));
        let Some(clip) = clip else { return };
        self.sound_is_paused = false;
        self.stop_preview();
        let volume = self.core.effective_volume(clip);
        let c = self.core.clip(clip).clone();
        let g = &self.core.sounds.arena[clip.sound];
        let (is_music, looped) = (
            g.master == crate::zombie::audio::game_sound::MasterVolume::Music,
            g.r#loop,
        );
        if c.event.is_some() {
            let Some(event) = c.event_description else {
                return;
            };
            let SoundCore { fmod, tables, .. } = &mut self.core;
            let inst = fmod.studio_system_create_event_instance(tables.named_event(event));
            if inst < 0 {
                return;
            }
            self.preview.instance = inst;
            fmod.studio_event_instance_set_volume(inst, volume);
            fmod.studio_event_instance_set_parameter_by_name(inst, "Occlusion", 0.0);
            fmod.studio_start_event(inst);
            if is_music {
                fmod.studio_event_instance_set_parameter_by_name(inst, "Volume", 10.0);
            }
        } else if let Some(file) = &c.file {
            let sound = self.core.load_sound(file, looped);
            if sound == 0 {
                return;
            }
            let fmod = &mut self.core.fmod;
            let channel = fmod.system_play_sound(sound, true);
            self.preview.channel = channel;
            fmod.channel_set_volume(channel, volume);
            fmod.channel_set_pitch(channel, c.pitch);
            if looped {
                fmod.channel_set_mode(channel, MODE_LOOP_NORMAL);
            }
            fmod.channel_set_paused(channel, false);
        }
    }

    /// zombie.GameSounds.stopPreview
    pub fn stop_preview(&mut self) {
        stop_track(&mut *self.core.fmod, &mut self.preview);
    }

    /// zombie.GameSounds.isPreviewPlaying
    pub fn is_preview_playing(&mut self) -> bool {
        let fmod = &mut self.core.fmod;
        if self.preview.instance != 0 {
            if fmod.studio_get_playback_state(self.preview.instance) == PLAYBACK_STOPPED {
                fmod.studio_release_event_instance(self.preview.instance);
                self.preview.instance = 0;
                return false;
            }
            return true;
        }
        if self.preview.channel != 0 && !fmod.channel_is_playing(self.preview.channel) {
            self.preview.channel = 0;
        }
        self.preview.channel != 0
    }

    // ---- CharacterSoundEmitter ----

    /// CharacterSoundEmitter(IsoGameCharacter): three emitters that share the character's parameters
    pub fn new_character_emitter(&mut self, parameters: ParameterListId) -> CharacterSoundEmitter {
        let mut make = || {
            let e = self.new_emitter();
            self.emitters[e].parameter_updater = Some(parameters);
            e
        };
        CharacterSoundEmitter {
            vocals: make(),
            footsteps: make(),
            extra: make(),
            footstep1: 0,
            footstep2: 0,
            parameters,
        }
    }
}

/// SoundManager.Music.stop / GameSounds.BankPreviewSound.stop
fn stop_track(fmod: &mut dyn Javafmod, m: &mut Music) {
    if m.instance != 0 {
        fmod.studio_event_instance_stop(m.instance, false);
        fmod.studio_release_event_instance(m.instance);
        m.instance = 0;
    }
    if m.channel != 0 {
        fmod.channel_stop(m.channel);
        m.channel = 0;
    }
}

const BULLET_HIT_SURFACES: [&str; 27] = [
    "Default",
    "Flesh",
    "Flesh_Hollow",
    "Concrete",
    "Plaster",
    "Stone",
    "Wood",
    "Wood_Solid",
    "Brick",
    "Metal",
    "Metal_Large",
    "Metal_Light",
    "Metal_Solid",
    "Glass",
    "Glass_Light",
    "Glass_Solid",
    "Cinderblock",
    "Plastic",
    "Ceramic",
    "Rubber",
    "Fabric",
    "Carpet",
    "Dirt",
    "Grass",
    "Gravel",
    "Sand",
    "Snow",
];

/// zombie.audio.parameters.ParameterBulletHitSurface.Material: the label of a MaterialType name (any case), Default
/// (0) for another
pub fn bullet_hit_surface(material: &str) -> i32 {
    BULLET_HIT_SURFACES
        .iter()
        .position(|m| m.eq_ignore_ascii_case(material))
        .unwrap_or(0) as i32
}

impl CharacterSoundEmitter {
    /// The handles of the two footstep slots.
    pub fn footstep_handles(&self) -> (i64, i64) {
        (self.footstep1, self.footstep2)
    }

    /// The three emitters in the order the original's stop methods go through them.
    pub fn parts(&self) -> [EmitterId; 3] {
        [self.extra, self.footsteps, self.vocals]
    }

    /// CharacterSoundEmitter.playVocals: FMODSoundBank.getVoice finds nothing in 42.23 (no Lua adds a voice), so the
    /// sound plays under its own name
    pub fn play_vocals(&self, a: &mut AudioSystem, file: &str) -> i64 {
        let (e, core) = a.emitter(self.vocals);
        e.play_sound(core, file)
    }

    /// CharacterSoundEmitter.playFootsteps
    pub fn play_footsteps(&mut self, a: &mut AudioSystem, file: &str) {
        let (e, core) = a.emitter(self.footsteps);
        let mut playing1 = e.is_playing(self.footstep1);
        let playing2 = e.is_playing(self.footstep2);
        if playing1 && playing2 {
            std::mem::swap(&mut self.footstep1, &mut self.footstep2);
            if e.restart(core, self.footstep2) {
                return;
            }
            e.stop_sound_local(core, self.footstep2);
            self.footstep2 = 0;
        } else if playing2 {
            self.footstep1 = self.footstep2;
            self.footstep2 = 0;
            playing1 = true;
        }
        let inst = e.play_sound(core, file);
        if !playing1 {
            self.footstep1 = inst;
        } else {
            self.footstep2 = inst;
        }
    }

    /// CharacterSoundEmitter.playSound (a visible character) / playSoundImpl
    pub fn play_sound(&self, a: &mut AudioSystem, file: &str) -> i64 {
        let (e, core) = a.emitter(self.extra);
        e.play_sound(core, file)
    }

    /// Runs `f` on each emitter: CharacterSoundEmitter.stopSound, setVolume, stopOrTriggerSound...
    pub fn each(
        &self,
        a: &mut AudioSystem,
        mut f: impl FnMut(&mut FmodSoundEmitter, &mut SoundCore),
    ) {
        for id in self.parts() {
            let (e, core) = a.emitter(id);
            f(e, core);
        }
    }

    /// The emitter that plays the sound: CharacterSoundEmitter.hasSustainPoints and triggerCue
    pub fn playing_part(&self, a: &AudioSystem, handle: i64) -> Option<EmitterId> {
        self.parts()
            .into_iter()
            .find(|&id| a.emitters[id].is_playing(handle))
    }

    /// CharacterSoundEmitter.isPlaying(long)
    pub fn is_playing(&self, a: &AudioSystem, handle: i64) -> bool {
        self.playing_part(a, handle).is_some()
    }

    /// CharacterSoundEmitter.isPlaying(String)
    pub fn is_playing_name(&self, a: &AudioSystem, alias: &str) -> bool {
        self.parts()
            .iter()
            .any(|&id| a.emitters[id].is_playing_name(alias))
    }

    /// CharacterSoundEmitter.isClear / isEmpty
    pub fn is_clear(&self, a: &AudioSystem) -> bool {
        self.parts().iter().all(|&id| a.emitters[id].is_empty())
    }

    /// CharacterSoundEmitter.hasSoundsToStart
    pub fn has_sounds_to_start(&self, a: &AudioSystem) -> bool {
        self.parts()
            .iter()
            .any(|&id| a.emitters[id].has_sounds_to_start())
    }

    /// CharacterSoundEmitter.set / setPos
    pub fn set_pos(&self, a: &mut AudioSystem, x: f32, y: f32, z: f32) {
        for id in self.parts() {
            a.emitters[id].set_pos(x, y, z);
        }
    }

    /// CharacterSoundEmitter.tick (vocals, footsteps, extra)
    pub fn tick(&self, a: &mut AudioSystem) {
        for id in [self.vocals, self.footsteps, self.extra] {
            let (e, core) = a.emitter(id);
            e.tick(core);
        }
    }

    /// IsoGameCharacter.updateEmitter of a character at (x, y, z); `listener` for a local player. The caller has set
    /// the `next` of the character's parameters.
    pub fn update_emitter(&self, a: &mut AudioSystem, (x, y, z): (f32, f32, f32), listener: bool) {
        a.core.list_update(self.parameters);
        if !a.emitter_update && !self.has_sounds_to_start(a) {
            if listener {
                self.set_pos(a, x, y, z);
                for id in [self.vocals, self.footsteps, self.extra] {
                    let (e, core) = a.emitter(id);
                    e.update_positions_only(core);
                }
            }
        } else {
            self.set_pos(a, x, y, z);
            self.tick(a);
        }
    }

    /// The character left the world: its emitters are free again
    pub fn dispose(self, a: &mut AudioSystem) {
        for id in self.parts() {
            a.drop_emitter(id);
        }
    }
}
