//! zombie.iso.objects.IsoFireManager.FireSounds: the crackling of the 20 fires nearest to the listener.
use crate::zombie::audio::ambient_walls::{own_emitter, stop_or_trigger};
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};

/// What a slot reads of an IsoFire. `fire`: its square and its number among the fires there, which tells it apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BurningFire {
    pub fire: ((i32, i32, i32), usize),
    pub life_stage: i32,
    pub smoke: bool,
    /// `IsoFire.isCampfire`
    pub campfire: bool,
}

impl BurningFire {
    /// zombie.iso.objects.IsoFireManager.FireSounds.shouldPlay
    fn should_play(&self) -> bool {
        self.smoke || self.life_stage <= 4
    }

    /// The value of ParameterFireSize for the stage, as Slot.playSound picks it
    fn size(&self) -> i32 {
        match self.life_stage {
            2 | 4 => 1,
            3 => 2,
            _ => 0,
        }
    }
}

/// zombie.iso.objects.IsoFireManager.FireSounds.Slot
#[derive(Default)]
struct Slot {
    fire: Option<((i32, i32, i32), usize)>,
    emitter: Option<EmitterId>,
    instance: i64,
    playing: bool,
}

impl Slot {
    /// zombie.iso.objects.IsoFireManager.FireSounds.Slot.playSound
    fn play_sound(&mut self, a: &mut AudioSystem, f: &BurningFire) {
        let id = *self.emitter.get_or_insert_with(|| own_emitter(a));
        let (x, y, z) = f.fire.0;
        let (e, core) = a.emitter(id);
        e.set_pos(x as f32 + 0.5, y as f32 + 0.5, z as f32);
        if f.campfire {
            if !e.is_playing_name("CampfireRunning") {
                self.instance = e.play_sound(core, "CampfireRunning");
            }
        } else if !f.smoke && !e.is_playing_name("Fire") {
            self.instance = e.play_sound(core, "Fire");
        }
        if self.instance != 0 {
            e.set_parameter_value_by_name(core, self.instance, "FireSize", f.size() as f32);
        }
        self.fire = Some(f.fire);
        self.playing = true;
        e.tick(core);
    }

    /// zombie.iso.objects.IsoFireManager.FireSounds.Slot.stopPlaying
    fn stop_playing(&mut self, a: &mut AudioSystem) {
        let Some(id) = self.emitter else { return };
        if self.instance != 0 {
            stop_or_trigger(a, id, self.instance);
            self.instance = 0;
        } else {
            let (e, core) = a.emitter(id);
            if !e.is_empty() {
                e.tick(core);
            }
        }
    }
}

/// zombie.iso.objects.IsoFireManager.FireSounds
pub struct FireSounds {
    slots: [Slot; 20],
}

impl Default for FireSounds {
    fn default() -> Self {
        FireSounds {
            slots: std::array::from_fn(|_| Slot::default()),
        }
    }
}

impl FireSounds {
    /// zombie.iso.objects.IsoFireManager.FireSounds.update, over the fires that called `updateSound` since the last one.
    /// `listener_distance_squared` is FMODParameterUtils.getClosestListenerDistanceSquared.
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        fires: &[BurningFire],
        listener_distance_squared: impl Fn(f32, f32, f32) -> f32,
    ) {
        for s in &mut self.slots {
            s.playing = false;
        }
        if !fires.is_empty() {
            let mut near: Vec<(f32, &BurningFire)> = fires
                .iter()
                .map(|f| {
                    let (x, y, z) = f.fire.0;
                    let d = listener_distance_squared(x as f32 + 0.5, y as f32 + 0.5, z as f32);
                    (d, f)
                })
                .collect();
            near.sort_by(|p, q| p.0.total_cmp(&q.0));
            near.truncate(self.slots.len());
            near.retain(|(_, f)| f.should_play());
            let mut new = Vec::new();
            for (_, f) in near {
                match self.slots.iter_mut().find(|s| s.fire == Some(f.fire)) {
                    Some(s) => s.play_sound(a, f),
                    None => new.push(f),
                }
            }
            for f in new {
                if let Some(s) = self.slots.iter_mut().find(|s| !s.playing) {
                    s.play_sound(a, f);
                }
            }
        }
        // stopNotPlaying
        for s in self.slots.iter_mut().filter(|s| !s.playing) {
            s.stop_playing(a);
            s.fire = None;
        }
    }

    /// zombie.iso.objects.IsoFireManager.FireSounds.Reset
    pub fn reset(&mut self, a: &mut AudioSystem) {
        for s in &mut self.slots {
            s.stop_playing(a);
            s.fire = None;
            s.playing = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The switch of Slot.playSound and shouldPlay: a fire that goes out (stage 5) is silent, smoke is not left out.
    #[test]
    fn the_stage_gives_the_size() {
        let fire = |life_stage, smoke| BurningFire {
            fire: ((0, 0, 0), 0),
            life_stage,
            smoke,
            campfire: false,
        };
        let sizes: Vec<i32> = (0..6).map(|s| fire(s, false).size()).collect();
        assert_eq!(sizes, [0, 0, 1, 2, 1, 0]);
        assert!(fire(4, false).should_play());
        assert!(!fire(5, false).should_play());
        assert!(fire(5, true).should_play());
    }
}
