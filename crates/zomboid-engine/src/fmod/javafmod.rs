//! fmod.javafmod / fmod.javafmodJNI: the native calls the sound classes make, as a trait, so that the ported logic runs
//! over the game's own FMOD (the desktop client) or over a recorder (the oracles).
//!
//! Handles are the original's native addresses: event instances and channels are `i64`, 0 for none. An event is its
//! index in `FmodTables::events`, a parameter its `globalIndex`.

/// FMOD_STUDIO_PLAYBACK_STATE.index
pub const PLAYBACK_PLAYING: i32 = 0;
pub const PLAYBACK_SUSTAINING: i32 = 1;
pub const PLAYBACK_STOPPED: i32 = 2;
pub const PLAYBACK_STARTING: i32 = 3;
pub const PLAYBACK_STOPPING: i32 = 4;

/// FMOD_STUDIO_EVENT_PROPERTY ordinals the emitter sets
pub const PROPERTY_MINIMUM_DISTANCE: i32 = 3;
pub const PROPERTY_MAXIMUM_DISTANCE: i32 = 4;

/// FMODManager.FMOD_LOOP_NORMAL, FMOD_2D, FMOD_3D: the channel modes used
pub const MODE_LOOP_NORMAL: i64 = 2;
pub const MODE_2D: i64 = 8;
pub const MODE_3D: i64 = 16;

/// One event or parameter as a call names it.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a> {
    pub index: usize,
    /// the event's path (`event:/...`) or the parameter's name
    pub name: &'a str,
}

/// The native calls, under the names of fmod.javafmod without their `FMOD_` prefixes.
pub trait Javafmod {
    // Studio events
    fn studio_system_create_event_instance(&mut self, event: Named) -> i64;
    fn studio_load_event_sample_data(&mut self, event: Named);
    fn studio_event_instance_set_property(&mut self, inst: i64, property: i32, value: f32);
    fn studio_event_instance_set_parameter_by_id(
        &mut self,
        inst: i64,
        parameter: Named,
        value: f32,
    );
    fn studio_event_instance_set_parameter_by_name(&mut self, inst: i64, name: &str, value: f32);
    fn studio_event_instance_set_volume(&mut self, inst: i64, volume: f32);
    /// FMOD_Studio_EventInstance3D
    fn studio_event_instance_3d(&mut self, inst: i64, x: f32, y: f32, z: f32);
    fn studio_start_event(&mut self, inst: i64);
    fn studio_event_instance_stop(&mut self, inst: i64, immediate: bool);
    fn studio_release_event_instance(&mut self, inst: i64);
    fn studio_event_instance_key_off(&mut self, inst: i64);
    /// FMOD_STUDIO_PLAYBACK_STATE.index
    fn studio_get_playback_state(&mut self, inst: i64) -> i32;
    fn studio_get_timeline_position(&mut self, inst: i64) -> i64;
    fn studio_event_instance_set_timeline_position(&mut self, inst: i64, position: i32);

    // Studio system
    fn studio_system_set_parameter_by_id(&mut self, parameter: Named, value: f32);
    /// GetVCA and VCA_SetVolume (when the VCA exists)
    fn studio_vca_set_volume(&mut self, path: &str, volume: f32);
    fn studio_bus_set_paused(&mut self, bus: &str, paused: bool);
    fn studio_set_num_listeners(&mut self, count: i32);
    fn studio_listener_3d(
        &mut self,
        listener: i32,
        position: [f32; 3],
        velocity: [f32; 3],
        forward: [f32; 3],
        up: [f32; 3],
    );
    fn system_set_reverb_default(&mut self, instance: i32, preset: i32);
    /// FMOD_ChannelGroup_Stop of the master channel group
    fn master_channel_group_stop(&mut self);
    /// FMOD_ChannelGroup_SetPaused of FMODManager.channelGroupInGameNonBankSounds
    fn non_bank_group_set_paused(&mut self, paused: bool);
    fn system_update(&mut self);

    // Core sounds (the `file =` clips)
    /// FMOD_System_CreateSound: 0 when the file does not load
    fn system_create_sound(&mut self, file: &str, mode: i64) -> i64;
    /// FMOD_System_PlaySound
    fn system_play_sound(&mut self, sound: i64, paused: bool) -> i64;
    fn channel_set_volume(&mut self, channel: i64, volume: f32);
    fn channel_set_pitch(&mut self, channel: i64, pitch: f32);
    fn channel_set_priority(&mut self, channel: i64, priority: i32);
    /// FMOD_Channel_SetChannelGroup with channelGroupInGameNonBankSounds
    fn channel_set_non_bank_group(&mut self, channel: i64);
    fn channel_set_mode(&mut self, channel: i64, mode: i64);
    fn channel_set_3d_attributes(&mut self, channel: i64, position: [f32; 3], velocity: [f32; 3]);
    fn channel_set_3d_level(&mut self, channel: i64, level: f32);
    fn channel_set_3d_min_max_distance(&mut self, channel: i64, min: f32, max: f32);
    fn channel_set_paused(&mut self, channel: i64, paused: bool);
    fn channel_is_playing(&mut self, channel: i64) -> bool;
    fn channel_stop(&mut self, channel: i64);
}
