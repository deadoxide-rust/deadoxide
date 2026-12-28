//! FMOD for the tests of the session's sounds: it plays nothing and tells what plays.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use zomboid_engine::fmod::javafmod::{Javafmod, Named, PLAYBACK_PLAYING, PLAYBACK_STOPPED};

#[derive(Default)]
struct State {
    events: BTreeMap<i64, String>,
    stopped: BTreeSet<i64>,
    parameters: Vec<String>,
}

#[derive(Clone, Default)]
pub struct Recorder(Rc<RefCell<State>>);

impl Recorder {
    fn play(&self, name: &str) -> i64 {
        let events = &mut self.0.borrow_mut().events;
        let handle = events.len() as i64 + 1;
        events.insert(handle, name.to_string());
        handle
    }

    fn log(&self, line: String) {
        self.0.borrow_mut().parameters.push(line);
    }

    /// The handles of the sounds that play and whose event has `part` in its name
    pub fn playing(&self, part: &str) -> Vec<i64> {
        let s = self.0.borrow();
        let all = s.events.iter();
        all.filter(|(h, e)| e.contains(part) && !s.stopped.contains(h))
            .map(|(h, _)| *h)
            .collect()
    }

    /// Every sound so far
    pub fn events(&self) -> Vec<String> {
        self.0.borrow().events.values().cloned().collect()
    }

    /// `<handle> <parameter>=<value>`, in order
    pub fn parameters(&self) -> Vec<String> {
        self.0.borrow().parameters.clone()
    }
}

impl Javafmod for Recorder {
    fn studio_system_create_event_instance(&mut self, event: Named) -> i64 {
        self.play(event.name)
    }
    fn studio_load_event_sample_data(&mut self, _: Named) {}
    fn studio_event_instance_set_property(&mut self, _: i64, _: i32, _: f32) {}
    fn studio_event_instance_set_parameter_by_id(
        &mut self,
        inst: i64,
        parameter: Named,
        value: f32,
    ) {
        self.log(format!("{inst} {}={value}", parameter.name));
    }
    fn studio_event_instance_set_parameter_by_name(&mut self, _: i64, _: &str, _: f32) {}
    fn studio_event_instance_set_volume(&mut self, _: i64, _: f32) {}
    fn studio_event_instance_3d(&mut self, _: i64, _: f32, _: f32, _: f32) {}
    fn studio_start_event(&mut self, _: i64) {}
    fn studio_event_instance_stop(&mut self, inst: i64, _: bool) {
        self.0.borrow_mut().stopped.insert(inst);
    }
    fn studio_release_event_instance(&mut self, _: i64) {}
    fn studio_event_instance_key_off(&mut self, inst: i64) {
        self.0.borrow_mut().stopped.insert(inst);
    }
    fn studio_get_playback_state(&mut self, inst: i64) -> i32 {
        if self.0.borrow().stopped.contains(&inst) {
            PLAYBACK_STOPPED
        } else {
            PLAYBACK_PLAYING
        }
    }
    fn studio_get_timeline_position(&mut self, _: i64) -> i64 {
        0
    }
    fn studio_event_instance_set_timeline_position(&mut self, _: i64, _: i32) {}
    fn studio_system_set_parameter_by_id(&mut self, _: Named, _: f32) {}
    fn studio_vca_set_volume(&mut self, _: &str, _: f32) {}
    fn studio_bus_set_paused(&mut self, _: &str, _: bool) {}
    fn studio_set_num_listeners(&mut self, _: i32) {}
    fn studio_listener_3d(&mut self, _: i32, _: [f32; 3], _: [f32; 3], _: [f32; 3], _: [f32; 3]) {}
    fn system_set_reverb_default(&mut self, _: i32, _: i32) {}
    fn master_channel_group_stop(&mut self) {}
    fn non_bank_group_set_paused(&mut self, _: bool) {}
    fn system_update(&mut self) {}
    fn system_create_sound(&mut self, file: &str, _: i64) -> i64 {
        self.play(file)
    }
    fn system_play_sound(&mut self, sound: i64, _: bool) -> i64 {
        sound
    }
    fn channel_set_volume(&mut self, _: i64, _: f32) {}
    fn channel_set_pitch(&mut self, _: i64, _: f32) {}
    fn channel_set_priority(&mut self, _: i64, _: i32) {}
    fn channel_set_non_bank_group(&mut self, _: i64) {}
    fn channel_set_mode(&mut self, _: i64, _: i64) {}
    fn channel_set_3d_attributes(&mut self, _: i64, _: [f32; 3], _: [f32; 3]) {}
    fn channel_set_3d_level(&mut self, _: i64, _: f32) {}
    fn channel_set_3d_min_max_distance(&mut self, _: i64, _: f32, _: f32) {}
    fn channel_set_paused(&mut self, _: i64, _: bool) {}
    fn channel_is_playing(&mut self, channel: i64) -> bool {
        !self.0.borrow().stopped.contains(&channel)
    }
    fn channel_stop(&mut self, channel: i64) {
        self.0.borrow_mut().stopped.insert(channel);
    }
}
