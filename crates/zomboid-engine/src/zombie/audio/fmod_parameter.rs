//! Core `zombie.audio` runtime types: FMOD parameters (`FMODParameter`,
//! `FMODLocalParameter`, `FMODGlobalParameter`, `FMODParameterId`,
//! `FMODParameterList`, `FMODParameterUtils`), sound banks/emitters
//! (`BaseSoundBank`, `DummySoundBank`, `BaseSoundEmitter`, `DummySoundEmitter`),
//! music intensity/threat state (`MusicIntensityEvent`, `MusicIntensityEvents`,
//! `MusicThreatStatus`, `MusicThreatStatuses`), sound instance limiter
//! (`SoundInstanceLimiter`, `SoundLimiterParams`), and ambient/tree/weapon sound
//! trackers (`FMODAmbientWallLevelData`, `FMODAmbientWalls`,
//! `LoopedRangedWeaponSounds`, `ObjectAmbientEmitters`, `TreeSoundManager`).
use std::collections::{BTreeMap, HashMap};

/// Scope of an FMOD Studio parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FmodParameterScope {
    Local,
    Global,
}

/// Static descriptor for a `zombie.audio.parameters.Parameter*` entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FmodParameterSpec {
    pub name: &'static str,
    pub scope: FmodParameterScope,
}

/// zombie.audio.FMODParameterId
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FmodParameterId {
    pub data1: u32,
    pub data2: u32,
}

/// zombie.audio.FMODParameter
#[derive(Clone, Debug, PartialEq)]
pub struct FmodParameter {
    pub name: String,
    pub global_index: Option<usize>,
    pub parameter_id: Option<FmodParameterId>,
    pub current_value: f32,
    pub scope: FmodParameterScope,
}

impl FmodParameter {
    /// zombie.audio.FMODParameter.FMODParameter
    pub fn new(name: impl Into<String>, scope: FmodParameterScope) -> Self {
        Self {
            name: name.into(),
            global_index: None,
            parameter_id: None,
            current_value: f32::NAN,
            scope,
        }
    }

    /// zombie.audio.FMODParameter.getName
    pub fn get_name(&self) -> &str {
        &self.name
    }

    /// zombie.audio.FMODParameter.getParameterID
    pub fn get_parameter_id(&self) -> Option<FmodParameterId> {
        self.parameter_id
    }

    /// zombie.audio.FMODParameter.getCurrentValue
    pub fn get_current_value(&self) -> f32 {
        self.current_value
    }

    /// zombie.audio.FMODParameter.update
    pub fn update(&mut self, next_value: f32) -> bool {
        if next_value != self.current_value {
            self.current_value = next_value;
            true
        } else {
            false
        }
    }

    /// zombie.audio.FMODParameter.resetToDefault
    pub fn reset_to_default(&mut self) {
        self.current_value = f32::NAN;
    }
}

/// zombie.audio.FMODLocalParameter
#[derive(Clone, Debug, PartialEq)]
pub struct FmodLocalParameter {
    pub base: FmodParameter,
    pub instances: Vec<i64>,
}

impl FmodLocalParameter {
    /// zombie.audio.FMODLocalParameter.FMODLocalParameter
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            base: FmodParameter::new(name, FmodParameterScope::Local),
            instances: Vec::new(),
        }
    }

    /// zombie.audio.FMODLocalParameter.calculateCurrentValue
    pub fn calculate_current_value(&self) -> f32 {
        0.0
    }

    /// zombie.audio.FMODLocalParameter.setCurrentValue
    pub fn set_current_value(&mut self, value: f32) {
        self.base.current_value = value;
    }

    /// zombie.audio.FMODLocalParameter.startEventInstance
    pub fn start_event_instance(&mut self, inst: i64) {
        self.instances.push(inst);
    }

    /// zombie.audio.FMODLocalParameter.stopEventInstance
    pub fn stop_event_instance(&mut self, inst: i64) {
        if let Some(pos) = self.instances.iter().position(|&v| v == inst) {
            self.instances.remove(pos);
        }
    }
}

/// zombie.audio.FMODGlobalParameter
#[derive(Clone, Debug, PartialEq)]
pub struct FmodGlobalParameter {
    pub base: FmodParameter,
}

impl FmodGlobalParameter {
    /// zombie.audio.FMODGlobalParameter.FMODGlobalParameter
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            base: FmodParameter::new(name, FmodParameterScope::Global),
        }
    }

    /// zombie.audio.FMODGlobalParameter.setCurrentValue
    pub fn set_current_value(&mut self, value: f32) {
        self.base.current_value = value;
    }

    /// zombie.audio.FMODGlobalParameter.startEventInstance
    pub fn start_event_instance(&mut self, _event_instance: i64) {}

    /// zombie.audio.FMODGlobalParameter.stopEventInstance
    pub fn stop_event_instance(&mut self, _event_instance: i64) {}
}

/// zombie.audio.FMODParameterList
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FmodParameterList {
    pub parameter_list: Vec<FmodParameter>,
    index_by_global: HashMap<usize, usize>,
}

impl FmodParameterList {
    /// zombie.audio.FMODParameterList.add
    pub fn add(&mut self, parameter: FmodParameter) {
        let idx = self.parameter_list.len();
        if let Some(g) = parameter.global_index {
            self.index_by_global.insert(g, idx);
        }
        self.parameter_list.push(parameter);
    }

    /// zombie.audio.FMODParameterList.get
    pub fn get(&self, global_index: usize) -> Option<&FmodParameter> {
        self.index_by_global
            .get(&global_index)
            .and_then(|&i| self.parameter_list.get(i))
    }

    /// zombie.audio.FMODParameterList.update
    pub fn update_all(&mut self, mut eval: impl FnMut(&str) -> f32) {
        for p in &mut self.parameter_list {
            let v = eval(&p.name);
            p.update(v);
        }
    }
}

/// zombie.audio.FMODParameterUtils
pub struct FmodParameterUtils;

impl FmodParameterUtils {
    /// zombie.audio.FMODParameterUtils.getFirstListener
    pub fn get_first_listener(listener_count: usize) -> Option<usize> {
        (listener_count > 0).then_some(0)
    }
}

/// zombie.audio.BaseSoundBank
pub trait BaseSoundBank {
    /// zombie.audio.BaseSoundBank.addVoice
    fn add_voice(&mut self, alias: &str, sound: &str, priority: f32);
    /// zombie.audio.BaseSoundBank.addFootstep
    fn add_footstep(
        &mut self,
        alias: &str,
        grass: &str,
        wood: &str,
        concrete: &str,
        upstairs: &str,
    );
}

/// zombie.audio.DummySoundBank
#[derive(Clone, Debug, Default)]
pub struct DummySoundBank;

impl BaseSoundBank for DummySoundBank {
    /// zombie.audio.DummySoundBank.addVoice
    fn add_voice(&mut self, _alias: &str, _sound: &str, _priority: f32) {}
    /// zombie.audio.DummySoundBank.addFootstep
    fn add_footstep(
        &mut self,
        _alias: &str,
        _grass: &str,
        _wood: &str,
        _concrete: &str,
        _upstairs: &str,
    ) {
    }
}

/// zombie.audio.BaseSoundEmitter
pub trait BaseSoundEmitter {
    /// zombie.audio.BaseSoundEmitter.setPos
    fn set_pos(&mut self, x: f32, y: f32, z: f32);
    /// zombie.audio.BaseSoundEmitter.playSound
    fn play_sound(&mut self, file: &str) -> i64;
    /// zombie.audio.BaseSoundEmitter.stopAll
    fn stop_all(&mut self);
    /// zombie.audio.BaseSoundEmitter.isEmpty
    fn is_empty(&self) -> bool;
    /// zombie.audio.BaseSoundEmitter.tick
    fn tick(&mut self);
}

/// zombie.audio.DummySoundEmitter
#[derive(Clone, Debug, Default)]
pub struct DummySoundEmitter {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl BaseSoundEmitter for DummySoundEmitter {
    /// zombie.audio.DummySoundEmitter.setPos
    fn set_pos(&mut self, x: f32, y: f32, z: f32) {
        self.x = x;
        self.y = y;
        self.z = z;
    }

    /// zombie.audio.DummySoundEmitter.playSound
    fn play_sound(&mut self, _file: &str) -> i64 {
        0
    }

    /// zombie.audio.DummySoundEmitter.stopAll
    fn stop_all(&mut self) {}

    /// zombie.audio.DummySoundEmitter.isEmpty
    fn is_empty(&self) -> bool {
        true
    }

    /// zombie.audio.DummySoundEmitter.tick
    fn tick(&mut self) {}
}

/// zombie.audio.MusicIntensityEvent
#[derive(Clone, Debug, PartialEq)]
pub struct MusicIntensityEvent {
    pub id: String,
    pub intensity: f32,
    pub duration_ms: i64,
    pub elapsed_time_ms: i64,
}

impl MusicIntensityEvent {
    /// zombie.audio.MusicIntensityEvent.MusicIntensityEvent
    pub fn new(id: impl Into<String>, intensity: f32, duration_ms: i64) -> Self {
        Self {
            id: id.into(),
            intensity,
            duration_ms,
            elapsed_time_ms: 0,
        }
    }

    /// zombie.audio.MusicIntensityEvent.getId
    pub fn get_id(&self) -> &str {
        &self.id
    }

    /// zombie.audio.MusicIntensityEvent.getIntensity
    pub fn get_intensity(&self) -> f32 {
        self.intensity
    }

    /// zombie.audio.MusicIntensityEvent.getDuration
    pub fn get_duration(&self) -> i64 {
        self.duration_ms
    }

    /// zombie.audio.MusicIntensityEvent.getElapsedTime
    pub fn get_elapsed_time(&self) -> i64 {
        self.elapsed_time_ms
    }
}

/// zombie.audio.MusicIntensityEvents
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicIntensityEvents {
    pub events: Vec<MusicIntensityEvent>,
    pub multiple: f32,
}

impl MusicIntensityEvents {
    /// zombie.audio.MusicIntensityEvents.addEvent
    pub fn add_event(
        &mut self,
        id: impl Into<String>,
        intensity: f32,
        duration_ms: i64,
        multiple: bool,
    ) {
        let id = id.into();
        if !multiple {
            if let Some(existing) = self.events.iter_mut().find(|e| e.id == id) {
                existing.intensity = intensity;
                existing.duration_ms = duration_ms;
                existing.elapsed_time_ms = 0;
                return;
            }
        }
        self.events
            .push(MusicIntensityEvent::new(id, intensity, duration_ms));
    }

    /// zombie.audio.MusicIntensityEvents.getIntensity
    pub fn get_intensity(&self) -> f32 {
        let sum: f32 = self.events.iter().map(|e| e.intensity).sum();
        sum.clamp(0.0, 100.0)
    }

    /// zombie.audio.MusicIntensityEvents.update
    pub fn update(&mut self, dt_ms: i64) {
        for e in &mut self.events {
            e.elapsed_time_ms += dt_ms;
        }
        self.events
            .retain(|e| e.duration_ms <= 0 || e.elapsed_time_ms < e.duration_ms);
    }

    /// zombie.audio.MusicIntensityEvents.clear
    pub fn clear(&mut self) {
        self.events.clear();
    }
}

/// zombie.audio.MusicThreatStatus
#[derive(Clone, Debug, PartialEq)]
pub struct MusicThreatStatus {
    pub id: String,
    pub intensity: f32,
}

impl MusicThreatStatus {
    /// zombie.audio.MusicThreatStatus.MusicThreatStatus
    pub fn new(id: impl Into<String>, intensity: f32) -> Self {
        Self {
            id: id.into(),
            intensity,
        }
    }

    /// zombie.audio.MusicThreatStatus.getId
    pub fn get_id(&self) -> &str {
        &self.id
    }

    /// zombie.audio.MusicThreatStatus.getIntensity
    pub fn get_intensity(&self) -> f32 {
        self.intensity
    }

    /// zombie.audio.MusicThreatStatus.setIntensity
    pub fn set_intensity(&mut self, intensity: f32) {
        self.intensity = intensity;
    }
}

/// zombie.audio.MusicThreatStatuses
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MusicThreatStatuses {
    pub statuses: Vec<MusicThreatStatus>,
}

impl MusicThreatStatuses {
    /// zombie.audio.MusicThreatStatuses.setStatus
    pub fn set_status(&mut self, id: &str, intensity: f32) {
        if let Some(s) = self.statuses.iter_mut().find(|s| s.id == id) {
            s.intensity = intensity;
        } else {
            self.statuses.push(MusicThreatStatus::new(id, intensity));
        }
    }

    /// zombie.audio.MusicThreatStatuses.getIntensity
    pub fn get_intensity(&self) -> f32 {
        self.statuses
            .iter()
            .map(|s| s.intensity)
            .fold(0.0f32, f32::max)
            .clamp(0.0, 100.0)
    }

    /// zombie.audio.MusicThreatStatuses.clear
    pub fn clear(&mut self) {
        self.statuses.clear();
    }
}

/// zombie.audio.SoundInstanceLimiter: of each group's sounds only the closest to the listener plays. `K` stands for
/// the object's identity.
#[derive(Clone, Debug)]
pub struct SoundInstanceLimiter<K> {
    groups: BTreeMap<String, Vec<(K, [f32; 3])>>,
}

impl<K> Default for SoundInstanceLimiter<K> {
    fn default() -> Self {
        Self {
            groups: BTreeMap::new(),
        }
    }
}

impl<K: PartialEq> SoundInstanceLimiter<K> {
    /// zombie.audio.SoundInstanceLimiter.startFrame
    pub fn start_frame(&mut self) {
        for group in self.groups.values_mut() {
            group.clear();
        }
    }

    /// zombie.audio.SoundInstanceLimiter.getActiveGroups, which also sorts each group. `distance_sq`:
    /// FMODParameterUtils.getClosestListenerDistanceSquared
    pub fn active_groups(&mut self, distance_sq: impl Fn([f32; 3]) -> f32) -> Vec<String> {
        let mut active = Vec::new();
        for (name, group) in &mut self.groups {
            if !group.is_empty() {
                group.sort_by(|a, b| distance_sq(a.1).total_cmp(&distance_sq(b.1)));
                active.push(name.clone());
            }
        }
        active
    }

    /// zombie.audio.SoundInstanceLimiter.register
    pub fn register(&mut self, object: K, sound_name: &str, at: [f32; 3]) {
        let group = self.groups.entry(sound_name.to_owned()).or_default();
        match group.iter_mut().find(|i| i.0 == object) {
            Some(i) => i.1 = at,
            None => group.push((object, at)),
        }
    }

    /// zombie.audio.SoundInstanceLimiter.isClosest
    pub fn is_closest(&self, object: &K, sound_name: &str) -> bool {
        let group = self.groups.get(sound_name);
        group
            .and_then(|g| g.first())
            .is_some_and(|i| i.0 == *object)
    }
}

/// zombie.audio.FMODAmbientWallLevelData
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FmodAmbientWallLevelData {
    pub level: i32,
    pub wall_segments: Vec<(f32, f32, f32, f32)>,
}

impl FmodAmbientWallLevelData {
    pub fn reset(&mut self) {
        self.wall_segments.clear();
    }
}

/// zombie.audio.FMODAmbientWalls
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FmodAmbientWalls {
    pub levels: Vec<FmodAmbientWallLevelData>,
}

impl FmodAmbientWalls {
    /// zombie.audio.FMODAmbientWalls.update
    pub fn update(&mut self) {}
}

/// zombie.audio.LoopedRangedWeaponSounds
#[derive(Clone, Debug, Default)]
pub struct LoopedRangedWeaponSounds {
    pub active_instances: HashMap<String, i64>,
}

impl LoopedRangedWeaponSounds {
    pub fn stop_all(&mut self) {
        self.active_instances.clear();
    }
}

/// zombie.audio.ObjectAmbientEmitters
#[derive(Clone, Debug, Default)]
pub struct ObjectAmbientEmitters {
    pub emitter_count: usize,
}

impl ObjectAmbientEmitters {
    /// zombie.audio.ObjectAmbientEmitters.update
    pub fn update(&mut self) {}
}

/// zombie.audio.TreeSoundManager
#[derive(Clone, Debug, Default)]
pub struct TreeSoundManager {
    pub active_trees: Vec<(i32, i32, i32)>,
}

impl TreeSoundManager {
    /// zombie.audio.TreeSoundManager.update
    pub fn update(&mut self) {}

    /// zombie.audio.TreeSoundManager.clear
    pub fn clear(&mut self) {
        self.active_trees.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmod_parameters_music_intensity_and_limiter() {
        let mut lp = FmodLocalParameter::new("PlayerHealth");
        lp.start_event_instance(42);
        lp.set_current_value(0.8);
        assert_eq!(lp.base.get_current_value(), 0.8);
        lp.stop_event_instance(42);
        assert!(lp.instances.is_empty());

        let mut list = FmodParameterList::default();
        let mut gp = FmodGlobalParameter::new("RainIntensity");
        gp.base.global_index = Some(3);
        list.add(gp.base);
        list.update_all(|n| if n == "RainIntensity" { 0.4 } else { 0.0 });
        assert_eq!(list.get(3).unwrap().get_current_value(), 0.4);

        let mut events = MusicIntensityEvents::default();
        events.add_event("combat", 30.0, 1000, false);
        events.add_event("horde", 50.0, 500, false);
        assert_eq!(events.get_intensity(), 80.0);
        events.update(600);
        assert_eq!(events.get_intensity(), 30.0);

        let mut threats = MusicThreatStatuses::default();
        threats.set_status("zombies", 65.0);
        assert_eq!(threats.get_intensity(), 65.0);

        let mut limiter = SoundInstanceLimiter::default();
        let from_origin = |[x, _, _]: [f32; 3]| x * x;
        limiter.register(1, "FryingFood", [5.0, 0.0, 0.0]);
        limiter.register(2, "FryingFood", [2.0, 0.0, 0.0]);
        limiter.register(3, "BoilingFood", [9.0, 0.0, 0.0]);
        limiter.register(1, "FryingFood", [4.0, 0.0, 0.0]);
        assert_eq!(
            limiter.active_groups(from_origin),
            ["BoilingFood", "FryingFood"]
        );
        assert!(limiter.is_closest(&2, "FryingFood") && !limiter.is_closest(&1, "FryingFood"));
        assert!(limiter.is_closest(&3, "BoilingFood") && !limiter.is_closest(&3, "Other"));
        limiter.start_frame();
        assert!(limiter.active_groups(from_origin).is_empty());
        assert!(!limiter.is_closest(&2, "FryingFood"));
    }
}
