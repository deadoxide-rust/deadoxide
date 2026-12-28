//! The sounds of the zombies: `IsoZombie`'s emitter and FMOD parameters, `ZombieVocalsManager` (20 voices),
//! `ZombieFootstepManager` and `ZombieThumpManager` (`BaseZombieSoundManager`). The simulation only leaves notes
//! (`ZombieCue`, `ZombieState`), so its RNG draws stay the same without a sound host; the host calls `update` once a
//! frame with every live zombie.
use std::collections::HashMap;

use crate::fmod::fmod::fmod_sound_emitter::{ParameterId, ParameterListId};
use crate::zombie::audio::audio_system::{AudioSystem, CharacterSoundEmitter};
use crate::zombie::audio::footstep::MovementType;

/// zombie.audio.parameters.ParameterZombieState.State: the index is the discriminant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZombieState {
    #[default]
    Idle,
    Eating,
    SearchTarget,
    LockTarget,
    AttackScratch,
    AttackLacerate,
    AttackBite,
    Hit,
    Death,
    Reanimate,
    Pushed,
    GettingUp,
    Attack,
    RunOver,
}

impl ZombieState {
    /// `State.valueOf(name)`; None is its IllegalArgumentException
    pub fn value_of(name: &str) -> Option<ZombieState> {
        use ZombieState as S;
        Some(match name {
            "Idle" => S::Idle,
            "Eating" => S::Eating,
            "SearchTarget" => S::SearchTarget,
            "LockTarget" => S::LockTarget,
            "AttackScratch" => S::AttackScratch,
            "AttackLacerate" => S::AttackLacerate,
            "AttackBite" => S::AttackBite,
            "Hit" => S::Hit,
            "Death" => S::Death,
            "Reanimate" => S::Reanimate,
            "Pushed" => S::Pushed,
            "GettingUp" => S::GettingUp,
            "Attack" => S::Attack,
            "RunOver" => S::RunOver,
            _ => return None,
        })
    }
}

/// A sound a zombie's simulation asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum ZombieCue {
    /// getEmitter().playSoundImpl(file, _)
    Play(String),
    /// The same, then setParameterValueByName(instance, name, value)
    With(String, &'static str, f32),
    /// SoundManager.PlayWorldSound(file, square, ..)
    World(String, (i32, i32, i32)),
    /// DoFootstepSound(type)
    Footstep(String),
    /// ZombieThumpManager.addCharacter with the thump flag, the "ThumpType" DoorClaw and the thump condition
    Thump {
        flag: i32,
        claw: bool,
        condition: f32,
    },
}

/// The notes of one zombie since the host took them. A host without sound never does: the notes stop at a bound.
#[derive(Clone, Debug, Default)]
pub struct ZombieNotes {
    pub cues: Vec<ZombieCue>,
    /// parameterZombieState.state
    pub state: ZombieState,
}

impl ZombieNotes {
    pub fn push(&mut self, cue: ZombieCue) {
        if self.cues.len() < 32 {
            self.cues.push(cue);
        }
    }
}

/// What the parameters and the managers read of a zombie this frame.
#[derive(Clone, Debug, Default)]
pub struct ZombieSoundState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// getCurrentSquare() != null
    pub has_square: bool,
    /// DistToProper(target), None without a target
    pub target_distance: Option<f32>,
    /// getCurrentBuilding() != null
    pub inside: bool,
    pub on_fire: bool,
    pub dead: bool,
    pub fake_dead: bool,
    /// The head's (x, y) of a prone zombie (CombatManager.getBoneWorldPos "Bip01_Head")
    pub prone_head: Option<(f32, f32)>,
    pub footstep_material: i32,
    pub footstep_material2: i32,
    pub shoe_type: i32,
}

/// The parameters in the order they are made; a list holds those the original has added so far.
const PARAMETERS: [&str; 8] = [
    "FootstepMaterial",
    "CharacterMovementSpeed",
    "FootstepMaterial2",
    "ShoeType",
    "CharacterInside",
    "CharacterOnFire",
    "PlayerDistance",
    "ZombieState",
];

struct Voice {
    emitter: CharacterSoundEmitter,
    list: ParameterListId,
    parameters: [ParameterId; 8],
    footstep_added: bool,
    vocal_added: bool,
    vocal_event: i64,
    movement: MovementType,
    seen: bool,
}

/// zombie.characters.BaseZombieSoundManager: at most `slots` sounds within `stale_ms`, the nearest zombies first.
#[derive(Clone, Debug)]
pub struct SoundSlots {
    times: Vec<i64>,
    stale_ms: i64,
}

impl SoundSlots {
    pub fn new(slots: usize, stale_ms: i64) -> SoundSlots {
        SoundSlots {
            times: vec![0; slots],
            stale_ms,
        }
    }

    /// getFreeSoundSlot
    fn free(&self, now: i64) -> Option<usize> {
        let mut oldest = (i64::MAX, None);
        for (i, &t) in self.times.iter().enumerate() {
            if t < oldest.0 {
                oldest = (t, Some(i));
            }
        }
        if now - oldest.0 < self.stale_ms {
            None
        } else {
            oldest.1
        }
    }

    /// update(): the characters (id, squared distance, has a square) whose sound plays now, nearest first
    pub fn update(&mut self, mut characters: Vec<(usize, f32, bool)>, now: i64) -> Vec<usize> {
        characters.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut out = Vec::new();
        for (id, _, has_square) in characters.into_iter().take(self.times.len()) {
            if has_square {
                let Some(slot) = self.free(now) else { break };
                out.push(id);
                self.times[slot] = now;
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    character: Option<usize>,
    playing: bool,
}

/// The change a frame of `VocalSlots` asks for: stop the voice of a zombie, or start it when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VocalChange {
    /// Slot.stopPlaying
    Stop(usize),
    /// The stop of the one whose slot another takes, in Slot.playSound
    Evict(usize),
    Start(usize),
}

/// zombie.characters.ZombieVocalsManager: the 20 nearest zombies have a voice, looked at each half second.
#[derive(Clone, Debug, Default)]
pub struct VocalSlots {
    slots: [Slot; 20],
    /// `objects`: added since the last update, in order
    objects: Vec<usize>,
    update_ms: i64,
}

impl VocalSlots {
    /// addCharacter
    pub fn add(&mut self, id: usize) {
        if !self.objects.contains(&id) {
            self.objects.push(id);
        }
    }

    /// update(): `distance` is the squared distance to the closest listener, None for a zombie without a square
    /// (shouldPlay) or gone.
    pub fn update(
        &mut self,
        now: i64,
        distance: impl Fn(usize) -> (f32, bool),
    ) -> Vec<VocalChange> {
        let mut out = Vec::new();
        if now - self.update_ms < 500 {
            return out;
        }
        self.update_ms = now;
        for s in &mut self.slots {
            s.playing = false;
        }
        let mut objects: Vec<(usize, f32, bool)> = std::mem::take(&mut self.objects)
            .into_iter()
            .map(|id| {
                let (d, plays) = distance(id);
                (id, d, plays)
            })
            .collect();
        objects.sort_by(|a, b| a.1.total_cmp(&b.1));
        objects.truncate(self.slots.len());
        for &(id, _, plays) in &objects {
            if plays {
                if let Some(j) = self.existing(id) {
                    self.play(j, id, &mut out);
                }
            }
        }
        for &(id, _, plays) in &objects {
            if plays && self.existing(id).is_none() {
                if let Some(j) = self.slots.iter().position(|s| !s.playing) {
                    self.play(j, id, &mut out);
                }
            }
        }
        for s in &mut self.slots {
            if !s.playing {
                if let Some(id) = s.character.take() {
                    out.push(VocalChange::Stop(id));
                }
            }
        }
        out
    }

    fn existing(&self, id: usize) -> Option<usize> {
        self.slots.iter().position(|s| s.character == Some(id))
    }

    /// Slot.playSound
    fn play(&mut self, slot: usize, id: usize, out: &mut Vec<VocalChange>) {
        let s = &mut self.slots[slot];
        if let Some(old) = s.character.filter(|&c| c != id) {
            out.push(VocalChange::Evict(old));
        }
        *s = Slot {
            character: Some(id),
            playing: true,
        };
        out.push(VocalChange::Start(id));
    }
}

/// zombie.characters.ZombieThumpManager.getThumpSound
pub fn thump_sound(flag: i32, claw: bool) -> &'static str {
    match (flag, claw) {
        (2, _) => "ZombieThumpWindowExtra",
        (3, _) => "ZombieThumpWindow",
        (4 | 7, true) => "ZombieClawMetal",
        (5, true) => "ZombieClawGarageDoor",
        (6, true) => "ZombieClawChainlinkFence",
        (8, true) => "ZombieClawWood",
        (4, false) => "ZombieThumpMetal",
        (5, false) => "ZombieThumpGarageDoor",
        (6, false) => "ZombieThumpChainlinkFence",
        (7, false) => "ZombieThumpMetalPoleFence",
        (8, false) => "ZombieThumpWood",
        _ => "ZombieThumpGeneric",
    }
}

/// zombie.characters.IsoZombie.getVoiceSoundName (`part` "Voice") and getBiteSoundName ("Bite")
pub fn voice_name(prefix: &str, speed_type: i32, choice: i32, part: &str) -> String {
    let sprinter = if speed_type == 1 { "Sprinter" } else { "" };
    let letter = match choice {
        2 => "B",
        3 => "C",
        _ => "A",
    };
    format!("{prefix}{sprinter}{part}{letter}")
}

/// zombie.characters.IsoZombie.DoFootstepSound(String): the movement type
fn movement_type(kind: &str) -> MovementType {
    match kind {
        "sneak_walk" => MovementType::SneakWalk,
        "sneak_run" => MovementType::SneakRun,
        "strafe" => MovementType::Strafe,
        "run" => MovementType::Run,
        "sprint" => MovementType::Sprint,
        _ => MovementType::Walk,
    }
}

/// One zombie of a frame.
pub struct ZombieFrame<'a> {
    pub id: usize,
    pub state: ZombieSoundState,
    pub notes: &'a mut ZombieNotes,
}

/// The listener: the local player.
#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub deaf: bool,
}

pub struct ZombieSounds {
    voices: HashMap<usize, Voice>,
    vocals: VocalSlots,
    footsteps: SoundSlots,
    thumps: SoundSlots,
}

impl Default for ZombieSounds {
    fn default() -> Self {
        ZombieSounds {
            voices: HashMap::new(),
            vocals: VocalSlots::default(),
            footsteps: SoundSlots::new(40, 500),
            thumps: SoundSlots::new(40, 100),
        }
    }
}

impl ZombieSounds {
    fn voice(&mut self, a: &mut AudioSystem, id: usize) -> &mut Voice {
        self.voices.entry(id).or_insert_with(|| {
            let list = a.core.new_parameter_list();
            let parameters = PARAMETERS.map(|name| a.core.new_local_parameter(name));
            // IsoZombie.initFMODParameters
            a.core.list_add(list, parameters[0]);
            Voice {
                emitter: a.new_character_emitter(list),
                list,
                parameters,
                footstep_added: false,
                vocal_added: false,
                vocal_event: 0,
                movement: MovementType::Walk,
                seen: true,
            }
        })
    }

    /// CombatManager.playHitSound with a ranged weapon: on the zombie, with BulletHitSurface
    pub fn bullet_hit(&mut self, a: &mut AudioSystem, id: usize, sound: &str, head: bool) {
        let surface = if head { "Flesh_Hollow" } else { "Flesh" };
        let value = super::audio_system::bullet_hit_surface(surface) as f32;
        let v = self.voice(a, id);
        play_with(a, &v.emitter, sound, "BulletHitSurface", value);
    }

    /// The zombies' part of a frame: the cues, updateVocalProperties and updateEmitter of each, then
    /// CollisionManager's update of the three managers. `voice_name` gives getVoiceSoundName (it may draw).
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        now_ms: i64,
        listener: Listener,
        zombies: &mut [ZombieFrame],
        mut voice_name: impl FnMut(usize) -> String,
    ) {
        // FMODParameterUtils.getClosestListenerDistanceSquared
        let distance = |s: &ZombieSoundState| {
            if listener.deaf {
                return f32::MAX;
            }
            let (dx, dy) = (listener.x - s.x, listener.y - s.y);
            let dz = listener.z * 3.0 - s.z * 3.0;
            dx * dx + dy * dy + dz * dz
        };
        let mut steps: Vec<(usize, f32, bool)> = Vec::new();
        let mut thumps: Vec<(usize, f32, bool)> = Vec::new();
        let mut thumped = HashMap::new();
        for v in self.voices.values_mut() {
            v.seen = false;
        }
        for z in zombies.iter_mut() {
            let s = &z.state;
            let id = z.id;
            let d = distance(s);
            self.voice(a, id).seen = true;
            for cue in std::mem::take(&mut z.notes.cues) {
                let v = self.voice(a, id);
                match cue {
                    ZombieCue::Play(file) => {
                        v.emitter.play_sound(a, &file);
                    }
                    ZombieCue::With(file, name, value) => {
                        play_with(a, &v.emitter, &file, name, value)
                    }
                    ZombieCue::World(file, at) => {
                        a.play_world_sound(&file, at);
                    }
                    ZombieCue::Footstep(kind) => {
                        if !std::mem::replace(&mut v.footstep_added, true) {
                            for p in 1..4 {
                                a.core.list_add(v.list, v.parameters[p]);
                            }
                        }
                        v.movement = movement_type(&kind);
                        if s.has_square
                            && a.is_listener_in_range(s.x, s.y, 15.0)
                            && !steps.iter().any(|&(i, ..)| i == id)
                        {
                            steps.push((id, d, true));
                        }
                    }
                    ZombieCue::Thump {
                        flag,
                        claw,
                        condition,
                    } => {
                        if thumped.insert(id, (flag, claw, condition)).is_none() {
                            thumps.push((id, d, s.has_square));
                        }
                    }
                }
            }
            // ParameterZombieState.calculateCurrentValue
            match (s.target_distance, z.notes.state) {
                (None, ZombieState::SearchTarget) => z.notes.state = ZombieState::Idle,
                (Some(_), ZombieState::Idle) => z.notes.state = ZombieState::SearchTarget,
                _ => {}
            }
            let in_range = a.is_listener_in_range(s.x, s.y, 70.0);
            let v = self.voice(a, id);
            // updateVocalProperties
            if v.vocal_event != 0 && !v.emitter.is_playing(a, v.vocal_event) {
                v.vocal_event = 0;
            }
            let adds = !s.dead && !s.fake_dead && in_range;
            if v.vocal_event != 0 && !s.dead && s.fake_dead {
                v.stop_vocals(a);
            }
            // updateEmitter
            let values = [
                s.footstep_material as f32,
                v.movement.label() as f32,
                s.footstep_material2 as f32,
                s.shoe_type as f32,
                if s.inside { 1.0 } else { 0.0 },
                if s.on_fire { 1.0 } else { 0.0 },
                s.target_distance.map_or(1000.0, |d| d.ceil()),
                z.notes.state as i32 as f32,
            ];
            for (&p, value) in v.parameters.iter().zip(values) {
                a.core.parameters[p].next = value;
            }
            let (x, y) = s.prone_head.unwrap_or((s.x, s.y));
            v.emitter.update_emitter(a, (x, y, s.z), false);
            if adds {
                self.vocals.add(id);
            }
        }
        // a zombie that left the world
        let gone: Vec<usize> = self
            .voices
            .iter()
            .filter(|(_, v)| !v.seen)
            .map(|(&id, _)| id)
            .collect();
        for id in gone {
            if let Some(v) = self.voices.remove(&id) {
                v.emitter.each(a, |e, core| {
                    e.stop_all(core);
                });
                v.emitter.dispose(a);
            }
        }
        // CollisionManager.ResolveContacts
        for id in self.footsteps.update(steps, now_ms) {
            if let Some(v) = self.voices.get_mut(&id) {
                v.emitter.play_footsteps(a, "ZombieFootstepsCombined");
            }
        }
        for id in self.thumps.update(thumps, now_ms) {
            if let (Some(v), Some(&(flag, claw, condition))) =
                (self.voices.get(&id), thumped.get(&id))
            {
                play_with(
                    a,
                    &v.emitter,
                    thump_sound(flag, claw),
                    "ObjectCondition",
                    (condition * 100.0).ceil(),
                );
            }
        }
        let frames: HashMap<usize, (f32, bool)> = zombies
            .iter()
            .map(|z| (z.id, (distance(&z.state), z.state.has_square)))
            .collect();
        let changes = self.vocals.update(now_ms, |id| {
            frames.get(&id).copied().unwrap_or((f32::MAX, false))
        });
        for change in changes {
            match change {
                VocalChange::Stop(id) | VocalChange::Evict(id) => {
                    if let Some(v) = self.voices.get_mut(&id) {
                        v.stop_vocals(a);
                    }
                }
                VocalChange::Start(id) => {
                    let Some(v) = self.voices.get_mut(&id).filter(|v| v.vocal_event == 0) else {
                        continue;
                    };
                    let name = voice_name(id);
                    if !std::mem::replace(&mut v.vocal_added, true) {
                        for p in 4..8 {
                            a.core.list_add(v.list, v.parameters[p]);
                        }
                    }
                    v.vocal_event = v.emitter.play_vocals(a, &name);
                }
            }
        }
    }

    /// getEmitter().playSoundImpl(file, _) of a zombie outside its own update
    pub fn play(&mut self, a: &mut AudioSystem, id: usize, file: &str) {
        self.voice(a, id).emitter.play_sound(a, file);
    }

    /// Every zombie leaves (the world ends).
    pub fn reset(&mut self, a: &mut AudioSystem) {
        for (_, v) in self.voices.drain() {
            v.emitter.each(a, |e, core| {
                e.stop_all(core);
            });
            v.emitter.dispose(a);
        }
        *self = ZombieSounds::default();
    }
}

impl Voice {
    fn stop_vocals(&mut self, a: &mut AudioSystem) {
        let inst = std::mem::take(&mut self.vocal_event);
        if inst != 0 {
            self.emitter
                .each(a, |e, core| e.stop_sound_local(core, inst));
        }
    }
}

fn play_with(
    a: &mut AudioSystem,
    emitter: &CharacterSoundEmitter,
    file: &str,
    name: &str,
    value: f32,
) {
    let inst = emitter.play_sound(a, file);
    emitter.each(a, |e, core| {
        e.set_parameter_value_by_name(core, inst, name, value)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_twenty_zombies_have_a_voice() {
        let mut v = VocalSlots::default();
        let at = |id: usize| (id as f32, true);
        (0..25).rev().for_each(|id| v.add(id));
        let first = v.update(1000, at);
        assert_eq!(first, (0..20).map(VocalChange::Start).collect::<Vec<_>>());
        // within the half second nothing changes
        assert!(v.update(1400, at).is_empty());
        // zombie 0 is gone: 20 takes its slot
        (1..25).for_each(|id| v.add(id));
        let next = v.update(1500, at);
        assert!(next.contains(&VocalChange::Evict(0)) && next.contains(&VocalChange::Start(20)));
        assert!(!next.contains(&VocalChange::Start(21)));
    }

    #[test]
    fn a_slot_is_busy_until_it_is_stale() {
        let mut s = SoundSlots::new(2, 500);
        let near = |ids: &[usize]| ids.iter().map(|&i| (i, i as f32, true)).collect();
        assert_eq!(s.update(near(&[3, 1, 2]), 1000), [1, 2]);
        assert!(s.update(near(&[1]), 1499).is_empty());
        assert_eq!(s.update(near(&[1]), 1500), [1]);
    }
}
