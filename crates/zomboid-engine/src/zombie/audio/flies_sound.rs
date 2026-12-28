//! zombie.FliesSound: the flies over the corpses of the chunks around the player, heard and (`has_flies`) seen.
use std::collections::HashMap;

use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};

type At = (i32, i32, i32);

/// zombie.FliesSound.FadeEmitter, of one chunk level
#[derive(Default)]
struct FadeEmitter {
    emitter: Option<EmitterId>,
    volume: f32,
    target_volume: f32,
    square: At,
    /// `sq.hasFlies()`
    has_flies: bool,
    /// it is in `fadeEmitters`
    fading: bool,
}

impl FadeEmitter {
    /// zombie.FliesSound.FadeEmitter.update: whether it is done
    fn update(&mut self, a: &mut AudioSystem, thirty_fps_multiplier: f32) -> bool {
        let Some(id) = self.emitter else { return true };
        let (e, core) = a.emitter(id);
        if self.volume < self.target_volume {
            self.volume += 0.01 * thirty_fps_multiplier;
            if self.volume >= self.target_volume {
                self.volume = self.target_volume;
                return true;
            }
        } else {
            self.volume += -0.01 * thirty_fps_multiplier;
            if self.volume <= 0.0 {
                self.volume = 0.0;
                e.stop_all(core);
                self.emitter = None;
                return true;
            }
        }
        e.set_volume_all(self.volume);
        false
    }

    fn fade_out(&mut self) {
        if self.emitter.is_some() {
            self.fading = true;
            self.target_volume = 0.0;
            self.has_flies = false;
        }
    }
}

/// What the player is to the flies: the chunk and level, the building (its index), the trait Deaf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FliesListener {
    pub chunk: At,
    pub building: Option<usize>,
    pub deaf: bool,
}

/// What ChunkLevelData.update asks of a loaded chunk level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorpsesOfLevel {
    /// `getSicknessFromCorpsesRate(corpseCount) > ZomboidGlobals.foodSicknessDecrease`
    pub enough: bool,
    /// `calcSoundPos`: the middle one of the squares with corpses, in the player's building
    pub sound_square: Option<At>,
}

/// zombie.FliesSound with the PlayerData of the one player.
#[derive(Default)]
pub struct FliesSound {
    last: Option<FliesListener>,
    refs: Vec<At>,
    levels: HashMap<At, FadeEmitter>,
}

impl FliesSound {
    /// zombie.FliesSound.update. `force`: a corpse came or went (`forceUpdate`); `level` gives a chunk level's corpses,
    /// None for a chunk that is not loaded.
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        listener: FliesListener,
        force: bool,
        thirty_fps_multiplier: f32,
        mut level: impl FnMut(At) -> Option<CorpsesOfLevel>,
    ) {
        if force || self.last != Some(listener) {
            self.last = Some(listener);
            let (wx, wy, z) = listener.chunk;
            let mut refs = Vec::with_capacity(9);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let at = (wx + dx, wy + dy, z);
                    if let Some(found) = level(at) {
                        self.update_level(a, at, found, listener.deaf);
                        refs.push(at);
                    }
                }
            }
            // ChunkLevelData.deref
            for at in std::mem::replace(&mut self.refs, refs) {
                if !self.refs.contains(&at) {
                    if let Some(f) = self.levels.get_mut(&at) {
                        f.fade_out();
                    }
                }
            }
        }
        for f in self.levels.values_mut().filter(|f| f.fading) {
            f.fading = !f.update(a, thirty_fps_multiplier);
        }
        self.levels
            .retain(|_, f| f.emitter.is_some() || f.has_flies || f.fading);
    }

    /// zombie.FliesSound.ChunkLevelData.update
    fn update_level(&mut self, a: &mut AudioSystem, at: At, found: CorpsesOfLevel, deaf: bool) {
        // a deaf player counts no corpses
        if !found.enough || deaf {
            if let Some(f) = self.levels.get_mut(&at) {
                if deaf {
                    f.volume = 0.0;
                }
                f.fade_out();
            }
            return;
        }
        let Some(square) = found.sound_square else {
            return;
        };
        let (x, y, z) = (square.0 as f32, square.1 as f32, at.2 as f32);
        let f = self.levels.entry(at).or_default();
        match f.emitter {
            None => {
                let id = a.get_free_emitter_at(x, y, z);
                let (e, core) = a.emitter(id);
                e.play_sound(core, "CorpseFlies");
                e.set_volume_all(0.0);
                f.emitter = Some(id);
                f.volume = 0.0;
                f.fading = true;
            }
            Some(id) => {
                a.emitter(id).0.set_pos(x, y, z);
                if f.target_volume != 1.0 {
                    f.fading = true;
                }
            }
        }
        f.target_volume = 1.0;
        f.square = square;
        f.has_flies = true;
    }

    /// The squares whose `hasFlies()` is true: CorpseFlies draws them.
    pub fn squares(&self) -> impl Iterator<Item = At> + '_ {
        self.levels
            .values()
            .filter(|f| f.has_flies)
            .map(|f| f.square)
    }

    /// zombie.FliesSound.reset, with ChunkData.removeFromWorld of every chunk
    pub fn reset(&mut self, a: &mut AudioSystem) {
        for (_, f) in self.levels.drain() {
            if let Some(id) = f.emitter {
                let (e, core) = a.emitter(id);
                e.stop_all(core);
            }
        }
        self.last = None;
        self.refs.clear();
    }
}
