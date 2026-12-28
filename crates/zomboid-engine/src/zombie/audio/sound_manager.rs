//! zombie.SoundManager (the music state bookkeeping only) and zombie.audio.parameters.ParameterMusicState.
//!
//! Ported: `SoundManager.setMusicState` and the `ParameterMusicState` it sets (`state`, `calculateCurrentValue`);
//! the values `SoundManager.updateMusic` feeds to its global music parameters on the main menu (`music_globals`);
//! the volumes `GameWindow.init` gives the settings VCAs (`settings_vca_volumes`); the bank list and init arguments
//! of `FMODManager.init`. Playback itself (FMOD Studio) lives in the desktop client (`zomboid-client/src/sound.rs`).
//! PLACEHOLDER: the in-game music parameters (intensity, threat, zombies visible/targeting) are 0 here, their values on
//! the main menu where there is no player; they are not computed in game.

/// zombie.audio.parameters.ParameterMusicState.State (the `label` is the FMOD parameter value)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicState {
    MainMenu,
    Loading,
    InGame,
    PauseMenu,
    Tutorial,
}

impl MusicState {
    /// zombie.audio.parameters.ParameterMusicState.State.label
    pub fn label(self) -> i32 {
        match self {
            MusicState::MainMenu => 0,
            MusicState::Loading => 1,
            MusicState::InGame => 2,
            MusicState::PauseMenu => 3,
            MusicState::Tutorial => 4,
        }
    }
}

/// zombie.audio.parameters.ParameterMusicState (`state` starts as `State.MainMenu`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParameterMusicState {
    state: MusicState,
}

impl Default for ParameterMusicState {
    fn default() -> Self {
        ParameterMusicState {
            state: MusicState::MainMenu,
        }
    }
}

impl ParameterMusicState {
    /// zombie.audio.parameters.ParameterMusicState.calculateCurrentValue
    pub fn calculate_current_value(&self) -> f32 {
        self.state.label() as f32
    }

    /// zombie.audio.parameters.ParameterMusicState.setState
    pub fn set_state(&mut self, state: MusicState) {
        self.state = state;
    }

    pub fn state(&self) -> MusicState {
        self.state
    }
}

/// zombie.SoundManager.updateMusic: the GameSound the music emitter keeps playing.
pub const MUSIC_COMBINED: &str = "MusicCombined";

/// fmod.fmod.FMODManager.init: the banks loaded from `media/sound/banks/<name>.bank`, in order (a missing
/// file only logs: 42.21 ships the first four).
pub const BANKS: [&str; 4] = [
    "ZomboidSound.strings",
    "ZomboidMusic",
    "ZomboidSound",
    "ZomboidSoundMP",
];

/// fmod.fmod.FMODManager.init: `FMOD_System_Init(1024, studioFlags, 131840 | profileFlags)` outside debug
/// (studio flags 0; 131840 = FMOD_INIT_CHANNEL_LOWPASS | CHANNEL_DISTANCEFILTER | VOL0_BECOMES_VIRTUAL). What the
/// native `fmodintegration64` shim does with them beyond FMOD_Studio_System_Initialize is UNKNOWN.
pub const INIT_MAX_CHANNELS: i32 = 1024;
pub const INIT_STUDIO_FLAGS: u32 = 0;
pub const INIT_FLAGS: u32 = 131840;

/// The options `SoundManager` reads (`Core.getOption*`, the options.ini ints).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundOptions {
    pub sound_volume: i32,
    pub music_volume: i32,
    pub ambient_volume: i32,
    pub vehicle_engine_volume: i32,
    pub music_library: i32,
    pub music_action_style: i32,
}

impl SoundOptions {
    /// The Core option fields (`optionSoundVolume`...) of `o`.
    pub fn from_core(o: &crate::zombie::core::core_options::CoreOptions) -> SoundOptions {
        SoundOptions {
            sound_volume: o.get("optionSoundVolume").int_value(),
            music_volume: o.get("optionMusicVolume").int_value(),
            ambient_volume: o.get("optionAmbientVolume").int_value(),
            vehicle_engine_volume: o.get("optionVehicleEngineVolume").int_value(),
            music_library: o.get("optionMusicLibrary").int_value(),
            music_action_style: o.get("optionMusicActionStyle").int_value(),
        }
    }
}

/// zombie.GameWindow.init (`setSoundVolume(getOptionSoundVolume() / 10.0F)` and the three after it) through
/// SoundManager.setSoundVolume / setMusicVolume / setAmbientVolume (which forces 1.0) / setVehicleEngineVolume:
/// the VCA path and the volume each one sets, in call order.
pub fn settings_vca_volumes(o: &SoundOptions) -> [(&'static str, f32); 4] {
    [
        ("vca:/Settings_Sfx", o.sound_volume as f32 / 10.0),
        ("vca:/Settings_Music", o.music_volume as f32 / 10.0),
        ("vca:/Settings_Ambience", 1.0),
        (
            "vca:/Settings_VehicleEngines",
            o.vehicle_engine_volume as f32 / 10.0,
        ),
    ]
}

/// The global parameters of SoundManager.fmodParameters (the order `Update` adds them) and the value each
/// `calculateCurrentValue` gives: ParameterMusicActionStyle, ParameterMusicIntensity (PLACEHOLDER 0),
/// ParameterMusicThreat (PLACEHOLDER 0), ParameterMusicLibrary, ParameterMusicState, ParameterMusicToggleMute
/// (`allowMusic ? 0 : 1`), ParameterMusicWakeState (Awake = 0 without a sleeping player), ParameterMusicZombiesTargeting
/// and ParameterMusicZombiesVisible (PLACEHOLDER 0: no zombies on the menu).
pub fn music_globals(
    sm: &SoundManager,
    o: &SoundOptions,
    allow_music: bool,
) -> [(&'static str, f32); 9] {
    let action_style = if o.music_action_style == 2 { 1.0 } else { 0.0 };
    let library = match o.music_library {
        2 => 1.0,
        3 => 2.0,
        _ => 0.0,
    };
    [
        ("MusicActionStyle", action_style),
        ("MusicIntensity", 0.0),
        ("MusicThreat", 0.0),
        ("MusicLibrary", library),
        (
            "MusicState",
            sm.parameter_music_state.calculate_current_value(),
        ),
        ("MusicToggleMute", if allow_music { 0.0 } else { 1.0 }),
        ("MusicWakeState", 0.0),
        ("MusicZombiesTargeting", 0.0),
        ("MusicZombiesVisible", 0.0),
    ]
}

/// The part of zombie.SoundManager that `setMusicState` touches (`parameterMusicState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SoundManager {
    pub parameter_music_state: ParameterMusicState,
}

impl SoundManager {
    /// zombie.SoundManager.setMusicState: the state name picks the ParameterMusicState state. An unknown name
    /// leaves it and gives back `DebugType.General.warn("unknown MusicState \"%s\"", stateName)`'s message.
    pub fn set_music_state(&mut self, state_name: &str) -> Option<String> {
        let state = match state_name {
            "MainMenu" => MusicState::MainMenu,
            "Loading" => MusicState::Loading,
            "InGame" => MusicState::InGame,
            "PauseMenu" => MusicState::PauseMenu,
            "Tutorial" => MusicState::Tutorial,
            _ => return Some(format!("unknown MusicState \"{state_name}\"")),
        };
        self.parameter_music_state.set_state(state);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values read from decompiled/zombie/audio/parameters/ParameterMusicState.java (State labels) and
    // SoundManager.setMusicState (switch cases).
    #[test]
    fn set_music_state_follows_the_java_switch() {
        let mut sm = SoundManager::default();
        assert_eq!(sm.parameter_music_state.calculate_current_value(), 0.0);
        for (name, label) in [
            ("Loading", 1.0),
            ("InGame", 2.0),
            ("PauseMenu", 3.0),
            ("Tutorial", 4.0),
            ("MainMenu", 0.0),
        ] {
            assert_eq!(sm.set_music_state(name), None);
            assert_eq!(sm.parameter_music_state.calculate_current_value(), label);
        }
        sm.set_music_state("Loading");
        assert_eq!(
            sm.set_music_state("loading").as_deref(),
            Some("unknown MusicState \"loading\"")
        );
        assert_eq!(sm.parameter_music_state.state(), MusicState::Loading);
    }
}
