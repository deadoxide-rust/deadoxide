//! The sounds of the animals: `IsoAnimal`'s emitter and its AnimalSoundState slots, AnimalVocalsManager (20 voices) and
//! AnimalFootstepManager. Nothing of it runs, and nothing is drawn, in a session without sound: there the original's
//! DummySoundManager has no listener in range.
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use super::super::exposed_player::with_tables;
use super::super::exposer::{Fail, JavaStatics};
use super::super::vehicles;
use super::{draw, on_all, on_animal};
use crate::java;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::zombie::audio::audio_system::{AudioSystem, CharacterSoundEmitter};
use crate::zombie::audio::zombie_sounds::{SoundSlots, VocalChange, VocalSlots};
use crate::zombie::characters::animals::animal_definitions::Sound;
use crate::zombie::characters::animals::live::ground::{Key, ThumpTarget};
use crate::zombie::characters::animals::live::LiveAnimal;
use crate::zombie::iso::iso_object::ObjectKind;

/// zombie.characters.animals.AnimalSoundState. `lastPlayedTimeMs` is only read by the debug windows.
#[derive(Clone, Debug, Default)]
struct SoundState {
    desired: Option<String>,
    desired_priority: i32,
    playing: Option<String>,
    instance: i64,
    priority: i32,
    interval_expire: HashMap<String, i64>,
}

impl SoundState {
    /// setDesiredSoundName, setDesiredSoundPriority
    fn desire(&mut self, sound: Option<&Sound>) {
        let name = sound.and_then(|v| v.sound_name.as_deref());
        self.desired = name
            .filter(|n| !java::trim(n).is_empty())
            .map(str::to_string);
        self.desired_priority = sound.map_or(0, |v| v.priority);
    }

    fn expires(&self, id: &str) -> i64 {
        self.interval_expire.get(id).copied().unwrap_or(0)
    }

    fn is_playing(&self, a: &AudioSystem, e: &CharacterSoundEmitter) -> bool {
        self.instance != 0 && e.is_playing(a, self.instance)
    }

    /// isPlaying(String)
    fn plays(&self, a: &AudioSystem, e: &CharacterSoundEmitter, name: Option<&str>) -> bool {
        let same = |(n, p): (&str, &str)| java::equals_ignore_case(n, p);
        self.is_playing(a, e) && name.zip(self.playing.as_deref()).is_some_and(same)
    }

    fn plays_desired(&self, a: &AudioSystem, e: &CharacterSoundEmitter) -> bool {
        self.desired.is_some() && self.is_playing(a, e) && self.playing == self.desired
    }

    fn should_play(&self, a: &AudioSystem, e: &CharacterSoundEmitter, now: i64) -> bool {
        let Some(name) = &self.desired else {
            return false;
        };
        self.plays_desired(a, e) || self.expires(name) == 0 || now >= self.expires(name)
    }

    fn stop(&mut self, a: &mut AudioSystem, e: &CharacterSoundEmitter) {
        if self.is_playing(a, e) {
            let instance = self.instance;
            e.each(a, |e, core| e.stop_or_trigger_sound_local(core, instance));
        }
        self.instance = 0;
        self.playing = None;
        self.priority = 0;
    }

    /// start(soundName, priority), without its world sound
    fn start(
        &mut self,
        a: &mut AudioSystem,
        e: &CharacterSoundEmitter,
        name: Option<&str>,
        priority: i32,
    ) -> i64 {
        self.stop(a, e);
        let Some(name) = name.filter(|n| !n.is_empty()) else {
            return 0;
        };
        self.playing = Some(name.to_string());
        self.instance = e.play_vocals(a, name);
        self.priority = priority;
        self.instance
    }
}

const VOICE: &str = "voice";

struct Voice {
    emitter: CharacterSoundEmitter,
    /// `animalSoundState`
    states: BTreeMap<String, SoundState>,
    next_footstep: Option<String>,
    force_next_idle: Option<&'static str>,
}

/// The animals' part of the sound: the voices by animal, and the two managers
pub struct AnimalVoices {
    voices: BTreeMap<Key, Voice>,
    vocals: VocalSlots,
    footsteps: SoundSlots,
    /// AnimalFootstepManager.characters
    stepping: Vec<Key>,
}

impl Default for AnimalVoices {
    fn default() -> Self {
        AnimalVoices {
            voices: BTreeMap::new(),
            vocals: VocalSlots::default(),
            footsteps: SoundSlots::new(20, 500),
            stepping: Vec::new(),
        }
    }
}

impl AnimalVoices {
    fn voice(&mut self, a: &mut AudioSystem, key: Key) -> &mut Voice {
        self.voices.entry(key).or_insert_with(|| {
            let list = a.core.new_parameter_list();
            Voice {
                emitter: a.new_character_emitter(list),
                states: BTreeMap::new(),
                next_footstep: None,
                force_next_idle: None,
            }
        })
    }
}

impl Voice {
    /// getAnimalSoundState(slot)
    fn state(&mut self, slot: &str) -> (&mut SoundState, &CharacterSoundEmitter) {
        if !self.states.contains_key(slot) {
            self.states.insert(slot.to_string(), SoundState::default());
        }
        let state = self.states.get_mut(slot).expect("just made");
        (state, &self.emitter)
    }
}

/// What a sound of a slot asks of the world: AnimalSoundState.start's addWorldSoundUnlessInvisible
type Heard = Vec<Key>;

/// Runs `f` with the sound and the voices; None without sound
fn with<R>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut AudioSystem, &mut AnimalVoices) -> R,
) -> Option<R> {
    let host = s.state.audio.borrow().clone()?;
    let mut a = host.system.borrow_mut();
    let mut v = s.state.live_animals.voices.borrow_mut();
    Some(f(&mut a, &mut v))
}

fn now(s: &JavaStatics) -> i64 {
    s.platform.current_time_millis.get()
}

fn breed_sound(s: &Rc<JavaStatics>, key: Key, id: &str) -> Result<Option<Sound>, Fail> {
    on_animal(s, key, |a| a.animal.data.breed.get_sound(Some(id)).cloned())
}

/// The world sounds of the voices that started (sandbox option AnimalSoundAttractZombies)
fn heard(s: &Rc<JavaStatics>, t: &mut KahluaThread, by: Heard) -> Result<(), Fail> {
    if by.is_empty() || !(vehicles::Cx { s, t }).sandbox_bool("AnimalSoundAttractZombies")? {
        return Ok(());
    }
    for key in by {
        let (at, radius, volume) = on_animal(s, key, |a| {
            let def = &a.animal.adef;
            (a.tile(), def.idle_sound_radius, def.idle_sound_volume)
        })?;
        if radius > 0.0 && volume > 0.0 {
            let source = super::object(s, key);
            let size = (radius as i32, volume as i32);
            super::super::fishing::world_sound(s, t, at, size, source)?;
        }
    }
    Ok(())
}

/// `getEmitter().playSoundImpl(name, null)`
pub fn play(s: &Rc<JavaStatics>, key: Key, name: &str) -> i64 {
    with(s, |a, v| v.voice(a, key).emitter.play_sound(a, name)).unwrap_or(0)
}

/// `getEmitter().stopOrTriggerSoundByName(name)`
pub fn stop_by_name(s: &Rc<JavaStatics>, key: Key, name: &str) {
    with(s, |a, v| {
        if let Some(v) = v.voices.get(&key) {
            (v.emitter).each(a, |e, core| e.stop_or_trigger_sound_by_name(core, name));
        }
    });
}

/// zombie.characters.animals.IsoAnimal.onPlayBreedSoundEvent
pub fn breed_sound_event(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    key: Key,
    id: &str,
) -> Result<(), Fail> {
    let step = ["run", "walk", "walkFront", "walkBack"];
    if !step.iter().any(|v| java::equals_ignore_case(v, id)) {
        return play_breed_sound(s, t, key, id).map(drop);
    }
    with(s, |a, v| {
        v.voice(a, key).next_footstep = Some(id.to_string());
        if !v.stepping.contains(&key) {
            v.stepping.push(key);
        }
    });
    Ok(())
}

/// zombie.characters.animals.IsoAnimal.playBreedSound
pub fn play_breed_sound(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    key: Key,
    id: &str,
) -> Result<i64, Fail> {
    let Some(sound) = breed_sound(s, key, id)? else {
        return Ok(0);
    };
    let Some(slot) = &sound.slot else {
        return Ok(play(
            s,
            key,
            sound.sound_name.as_deref().unwrap_or_default(),
        ));
    };
    let now = now(s);
    let started = with(s, |a, v| {
        let (state, e) = v.voice(a, key).state(slot);
        if state.is_playing(a, e) && state.priority > sound.priority {
            return 0;
        }
        state.desire(Some(&sound));
        if java::equals_ignore_case(id, "death") {
            let name = sound.sound_name.clone().unwrap_or_default();
            state.interval_expire.insert(name, now + 10000);
        }
        state.start(a, e, sound.sound_name.as_deref(), sound.priority)
    })
    .unwrap_or(0);
    if started != 0 {
        heard(s, t, vec![key])?;
    }
    Ok(started)
}

/// zombie.characters.animals.IsoAnimal.playStressedSound
pub fn play_stressed_sound(s: &Rc<JavaStatics>, key: Key) -> Result<(), Fail> {
    let (dead, sound) = on_animal(s, key, |a| {
        let sound = a.animal.data.breed.get_sound(Some("stressed")).cloned();
        (a.is_dead(), sound)
    })?;
    with(s, |a, v| {
        let voice = v.voice(a, key);
        let (state, e) = voice.state(VOICE);
        if dead {
            state.desire(None);
            return;
        }
        let Some(sound) = sound else {
            state.desire(None);
            return;
        };
        if state.is_playing(a, e) && sound.priority < state.priority {
            return;
        }
        let name = sound.sound_name.clone().unwrap_or_default();
        state.interval_expire.insert(name, 0);
        state.desire(Some(&sound));
        voice.force_next_idle = Some("stressed");
    });
    Ok(())
}

/// The end of IsoGridSquare.AddWorldInventoryItem's animal branch: its voice waits before the next of these sounds
pub fn put_down(s: &Rc<JavaStatics>, key: Key, waits: &[(String, i32)]) {
    let now = now(s);
    with(s, |a, v| {
        let (state, _) = v.voice(a, key).state(VOICE);
        for (name, seconds) in waits {
            let until = now + i64::from(*seconds) * 1000;
            state.interval_expire.insert(name.clone(), until);
        }
    });
}

/// The voice part of zombie.characters.animals.IsoAnimal.unloaded
pub fn unloaded(s: &Rc<JavaStatics>, key: Key) {
    with(s, |a, v| {
        if let Some(v) = v.voices.get_mut(&key) {
            let (state, e) = v.state(VOICE);
            state.desire(None);
            state.stop(a, e);
        }
    });
}

/// zombie.ai.states.animals.AnimalAttackState.playDamageFenceSound
pub fn thump(s: &Rc<JavaStatics>, key: Key, target: ThumpTarget) -> Result<(), Fail> {
    let at = on_animal(s, key, |a| (a.animal.x, a.animal.y))?;
    if with(s, |a, _| a.is_listener_in_range(at.0, at.1, 40.0)) != Some(true) {
        return Ok(());
    }
    let (x, y, z) = target.square;
    let name = with_tables(s, |g, t| {
        use crate::zombie::iso::iso_grid_square::GetSquare;
        let square = g.get_grid_square(x, y, z);
        let Some(o) = square.and_then(|q| q.objects.get(target.index as usize)) else {
            return Ok(None);
        };
        let Some(sprite) = o.sprite else {
            return Ok(None);
        };
        let get = |k: &str| t.sprites.sprite(sprite).properties.get(&t.alias, k);
        let own = get("ThumpSound").filter(|v| !java::trim(v).is_empty());
        let closed = match &o.kind {
            ObjectKind::IsoDoor(d) => d.closed_sprite,
            ObjectKind::IsoThumpable(v) => v.closed_sprite,
            _ => None,
        };
        let prefix = closed.and_then(|r| t.sprites.sprite(r).properties.get(&t.alias, "DoorSound"));
        let sound = own.map(str::to_string).or_else(|| match &o.kind {
            ObjectKind::IsoDoor(_) => Some(
                super::super::object_state::door_thump_sound(prefix)
                    .unwrap_or("ZombieThumpGeneric")
                    .to_string(),
            ),
            ObjectKind::IsoThumpable(v) => Some(
                (v.is_door
                    .then(|| super::super::object_state::door_thump_sound(prefix)))
                .flatten()
                .map_or_else(|| v.thump_sound.clone(), str::to_string),
            ),
            _ => None,
        });
        if let Some(sound) = sound.filter(|v| !java::trim(v).is_empty()) {
            return Ok(Some(match &*sound {
                "ZombieThumpMetal" => "AnimalThumpMetal",
                "ZombieThumpMetalPoleFence" => "AnimalThumpMetalPoleGate",
                "ZombieThumpChainlinkFence" => "AnimalThumpChainlinkFence",
                _ => "AnimalThumpGeneric",
            }));
        }
        let low = get("FenceTypeLow");
        let kind = low.or_else(|| get("FenceTypeHigh"));
        Ok(kind.map(|kind| match kind {
            "Barbwire" if low.is_some() => "AnimalThumpChainlinkFence",
            "Metal" => "AnimalThumpMetal",
            "MetalGate" => "AnimalThumpMetalPoleGate",
            _ => "AnimalThumpGeneric",
        }))
    })?;
    if let Some(name) = name {
        play(s, key, name);
    }
    Ok(())
}

/// zombie.characters.animals.IsoAnimal.chooseIdleSound
fn choose_idle_sound(
    s: &Rc<JavaStatics>,
    a: &mut AudioSystem,
    voice: &mut Voice,
    animal: &LiveAnimal,
    now: i64,
) -> Result<(), Fail> {
    let forced = voice.force_next_idle;
    let (state, e) = voice.state(VOICE);
    let breed = &animal.animal.data.breed;
    let mut desired = "idle";
    let stressed = breed.get_sound(Some("stressed"));
    let stress = animal.animal.stress_level;
    let still = stressed.is_some_and(|v| state.plays(a, e, v.sound_name.as_deref()));
    if still || stress > 50.0 && (draw(s, |r| r.next(100))? as f32) < stress {
        desired = "stressed";
    }
    if desired == "idle"
        && breed.get_sound(Some("idle_walk")).is_some()
        && animal.is_animal_moving()
    {
        desired = "idle_walk";
    }
    let sound = breed.get_sound(Some(forced.unwrap_or(desired)));
    if state.is_playing(a, e) && sound.is_some_and(|v| v.priority < state.priority) {
        return Ok(());
    }
    state.desire(sound);
    let Some(sound) = sound else {
        return Ok(());
    };
    let name = sound.sound_name.as_deref().unwrap_or_default();
    if state.plays_desired(a, e) && sound.is_interval_valid() && state.expires(name) < now {
        let wait = draw(s, |r| r.next_range(sound.interval_min, sound.interval_max))?;
        let until = now + i64::from(wait) * 1000;
        state.interval_expire.insert(name.to_string(), until);
    }
    if forced.is_some() && state.plays(a, e, sound.sound_name.as_deref()) {
        voice.force_next_idle = None;
    }
    Ok(())
}

/// updateRunLoopingSound and updateWalkLoopingSound; true when the sound started
fn update_looping_sound(
    a: &mut AudioSystem,
    voice: &mut Voice,
    animal: &LiveAnimal,
    (id, nodes): (&str, [&str; 2]),
) -> bool {
    let Some(sound) = animal.animal.data.breed.get_sound(Some(id)) else {
        return false;
    };
    let Some(slot) = &sound.slot else {
        return false;
    };
    let moves = (animal.anim.as_ref()).is_some_and(|v| v.animator.root_layer_has_node(&nodes))
        && a.is_listener_in_range(animal.animal.x, animal.animal.y, 10.0);
    let (state, e) = voice.state(slot);
    if state.is_playing(a, e) {
        if !moves {
            state.stop(a, e);
        }
    } else if moves {
        state.desire(Some(sound));
        return state.start(a, e, sound.sound_name.as_deref(), sound.priority) != 0;
    }
    false
}

/// The animals' part of a frame: updateEmitter, updateVocalProperties and updateLoopingSounds of each, then
/// CollisionManager's update of the two managers.
pub fn update(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<(), Fail> {
    let now = now(s);
    let mut started: Heard = Vec::new();
    let mut steps: Vec<(Key, String)> = Vec::new();
    let done: Option<Result<(), Fail>> = with(s, |a, v| {
        on_all(s, |live| {
            let animals: Vec<(Key, &LiveAnimal)> =
                live.iter().filter(|(_, a)| !a.deleted).collect();
            for (key, animal) in &animals {
                let known = v.voices.contains_key(key);
                let at = (animal.animal.x, animal.animal.y, animal.animal.z);
                // the vocal part: IsoCell.ProcessObjects, or BaseVehicle.update for one in a trailer
                let in_vehicle = animal.vehicle.is_some();
                let in_cell = animal.in_world
                    && !in_vehicle
                    && animal.hutch.is_none()
                    && !animal.in_container
                    && !animal.animal.on_hook;
                let speaks = in_cell || in_vehicle && !animal.is_dead();
                let near = speaks && a.is_listener_in_range(at.0, at.1, 70.0);
                if !known && !near {
                    continue;
                }
                let voice = v.voice(a, *key);
                voice.emitter.update_emitter(a, at, false);
                if speaks {
                    let (state, e) = voice.state(VOICE);
                    if state.instance != 0 && !e.is_playing(a, state.instance) {
                        state.stop(a, e);
                    }
                    if near && !animal.is_dead() {
                        choose_idle_sound(s, a, voice, animal, now)?;
                    }
                }
                if in_cell {
                    for loops in [
                        ("runloop", ["runPathfind", "run"]),
                        ("walkloop", ["defaultPathfind", "defaultWalk"]),
                    ] {
                        if update_looping_sound(a, voice, animal, loops) {
                            started.push(*key);
                        }
                    }
                }
                if near {
                    v.vocals.add(*key as usize);
                }
            }
            // an animal that is no more: what it plays ends by itself, but not what would never end
            let gone: Vec<Key> = (v.voices.keys().copied())
                .filter(|k| !animals.iter().any(|(key, _)| key == k))
                .collect();
            for key in gone {
                let Some(voice) = v.voices.get_mut(&key) else {
                    continue;
                };
                for (slot, state) in &mut voice.states {
                    if slot != VOICE {
                        state.stop(a, &voice.emitter);
                    }
                }
                voice.emitter.tick(a);
                if voice.emitter.is_clear(a) {
                    if let Some(voice) = v.voices.remove(&key) {
                        voice.emitter.dispose(a);
                    }
                }
            }

            let distance: HashMap<Key, f32> = (animals.iter())
                .map(|(key, n)| {
                    let at = [n.animal.x, n.animal.y, n.animal.z];
                    (*key, a.closest_listener_distance_sq(at))
                })
                .collect();
            let found = |key: Key| animals.iter().find(|(k, _)| *k == key).map(|(_, a)| *a);
            // AnimalVocalsManager.update
            let voices = &mut v.voices;
            let changes = v.vocals.update(now, |id| {
                let key = id as Key;
                let Some(n) = found(key) else {
                    return (f32::MAX, false);
                };
                let here = n.vehicle.is_some() || n.current.is_some();
                let voice = voices.get(&key);
                let state = voice.and_then(|v| Some((v.states.get(VOICE)?, &v.emitter)));
                let wants = state.is_some_and(|(state, e)| state.should_play(a, e, now));
                (distance[&key], !n.is_dead() && here && wants)
            });
            for change in changes {
                let (VocalChange::Start(id) | VocalChange::Stop(id) | VocalChange::Evict(id)) =
                    change;
                let key = id as Key;
                let Some(voice) = voices.get_mut(&key) else {
                    continue;
                };
                let (state, e) = voice.state(VOICE);
                match change {
                    VocalChange::Start(_) => {
                        if !state.plays_desired(a, e) {
                            let name = state.desired.clone();
                            let priority = state.desired_priority;
                            if state.start(a, e, name.as_deref(), priority) != 0 {
                                started.push(key);
                            }
                        }
                    }
                    // the voice of one that died goes on to its end
                    VocalChange::Stop(_) if found(key).is_none_or(LiveAnimal::is_dead) => {}
                    VocalChange::Stop(_) | VocalChange::Evict(_) => state.stop(a, e),
                }
            }
            // AnimalFootstepManager.update
            let near = std::mem::take(&mut v.stepping).into_iter();
            let near = near.filter_map(|key| {
                let n = found(key)?;
                Some((key as usize, distance[&key], n.current.is_some()))
            });
            for id in v.footsteps.update(near.collect(), now) {
                let key = id as Key;
                // playNextFootstepSound
                let id = voices.get_mut(&key).and_then(|v| v.next_footstep.take());
                steps.extend(id.map(|id| (key, id)));
            }
            Ok(())
        })?
    });
    done.unwrap_or(Ok(()))?;
    for (key, id) in steps {
        play_breed_sound(s, t, key, &id)?;
    }
    heard(s, t, started)
}

/// The world is gone, and SoundManager.stop stopped everything: AnimalVocalsManager.Reset
pub fn reset(s: &Rc<JavaStatics>, a: &mut AudioSystem) {
    for (_, v) in s.state.live_animals.voices.take().voices {
        v.emitter.each(a, |e, core| {
            e.stop_all(core);
        });
        v.emitter.dispose(a);
    }
}
