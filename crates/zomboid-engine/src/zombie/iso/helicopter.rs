//! zombie.iso.Helicopter: the chopper that looks for the player, single player. What a save keeps of it is
//! `meta_tracker::Helicopter`.
use super::meta_tracker::{Helicopter, HelicopterState};
use super::vector2::Vector2;
use crate::fmod::fmod::fmod_sound_emitter::SoundCore;
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::random::rand_abstract::RandAbstract;

const MAX_BOTHER_SECONDS: f32 = 60.0;
const MAX_UNSEEN_SECONDS: f32 = 15.0;
const TIME_TO_NEXT_CHOPPER_SOUND_MIN: f32 = 3.0;
const TIME_TO_NEXT_CHOPPER_SOUND_MAX: f32 = 15.0;

/// zombie.iso.IsoUtils.DistanceToSquared
fn distance_to_squared(from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let (dx, dy) = (f64::from(to_x - from_x), f64::from(to_y - from_y));
    (dx * dx + dy * dy) as f32
}

/// The fields a save does not hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flight {
    /// `target` (the one player)
    pub target: bool,
    pub time_since_chopper_saw_player: f32,
    pub hover_time: f32,
    pub search_time: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub move_: Vector2,
    pub time_since_chopper_sound: f32,
    pub time_to_next_chopper_sound: f32,
}

/// `soundStarted`, `volume`, `occlusion` and the static `inst`: 0 for none
#[derive(Clone, Copy, Debug, Default)]
pub struct HelicopterSound {
    started: bool,
    volume: f32,
    occlusion: f32,
    inst: i64,
}

/// The player as the helicopter looks at them.
#[derive(Clone, Copy, Debug)]
pub struct Quarry {
    pub x: f32,
    pub y: f32,
    pub dead: bool,
    pub deaf: bool,
    /// `getCurrentSquare() == null || getCurrentSquare().has(IsoFlagType.exterior)`
    pub exterior: bool,
    /// isOutdoors(square) && !isInForest(square)
    pub visible: bool,
}

/// What a step asks of the world: `WorldSoundManager.addSound(null, x, y, 0, 500, 500)` and
/// `triggerMusicIntensityEvent("HelicopterOverhead")`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    pub world_sound: Option<(i32, i32)>,
    pub overhead: bool,
}

/// zombie.iso.Helicopter.isForestZone(String)
pub fn is_forest_zone(zone_type: Option<&str>) -> bool {
    matches!(zone_type, Some("Forest" | "DeepForest"))
}

impl Helicopter {
    /// zombie.iso.Helicopter.pickRandomTarget. `players.get(Rand.Next(players.size()))` draws for the one player too
    pub fn pick_random_target<R: JavaRandom>(
        &mut self,
        player: Option<&Quarry>,
        rand: &mut RandAbstract<R>,
    ) {
        match player.filter(|p| !p.dead) {
            None => {
                self.deactivate();
                self.flight.target = false;
            }
            Some(p) => {
                rand.next(1);
                self.set_target(p);
            }
        }
    }

    /// zombie.iso.Helicopter.setTarget
    fn set_target(&mut self, p: &Quarry) {
        self.flight.target = true;
        self.x = p.x + 1000.0;
        self.y = p.y + 1000.0;
        self.head_for(p.x, p.y, 0.5);
        self.state = Some(HelicopterState::Arriving);
        self.activate();
    }

    fn head_for(&mut self, x: f32, y: f32, speed: f32) {
        let f = &mut self.flight;
        f.target_x = x;
        f.target_y = y;
        f.move_.x = x - self.x;
        f.move_.y = y - self.y;
        f.move_.normalize();
        f.move_.set_length(speed);
    }

    /// The single-player part of zombie.iso.Helicopter.load
    pub fn loaded(&mut self, player: Option<&Quarry>) {
        if !self.active {
            return;
        }
        match player {
            None => self.active = false,
            Some(p) => {
                self.flight.target = true;
                self.head_for(p.x, p.y, 0.5);
            }
        }
    }

    /// zombie.iso.Helicopter.update, without its updateSound (`HelicopterSound::update`, when it is still active).
    /// `time_delta`: GameTime.getTimeDelta; `multiplier`: getThirtyFPSMultiplier
    pub fn update<R: JavaRandom>(
        &mut self,
        player: Option<&Quarry>,
        time_delta: f32,
        multiplier: f32,
        rand: &mut RandAbstract<R>,
    ) -> Told {
        let mut told = Told::default();
        if !self.active {
            return told;
        }
        let target = player.filter(|p| self.flight.target && !p.dead);
        let left = distance_to_squared(self.x, self.y, self.flight.target_x, self.flight.target_y);
        match (self.state, target) {
            (Some(HelicopterState::Leaving), _) => {
                // IsoPlayer.getPlayers: the dead count too
                if !player.is_some_and(|p| self.distance_sq(p) < 1_000_000.0) {
                    self.deactivate();
                    return told;
                }
            }
            (Some(_), None) => self.state = Some(HelicopterState::Leaving),
            (Some(HelicopterState::Arriving), Some(p)) => {
                if left < 4.0 {
                    self.state = Some(HelicopterState::Hovering);
                    self.flight.hover_time = 0.0;
                    self.flight.search_time = 0.0;
                    self.flight.time_since_chopper_saw_player = 0.0;
                } else {
                    self.head_for(p.x, p.y, 0.75);
                }
            }
            (Some(HelicopterState::Hovering), Some(p)) => {
                let f = &mut self.flight;
                f.hover_time += time_delta;
                if f.hover_time + f.search_time > MAX_BOTHER_SECONDS {
                    self.state = Some(HelicopterState::Leaving);
                } else {
                    let mut lost = false;
                    if !p.visible {
                        f.time_since_chopper_saw_player += time_delta;
                        lost = f.time_since_chopper_saw_player > MAX_UNSEEN_SECONDS;
                    }
                    if lost {
                        self.state = Some(HelicopterState::Searching);
                    } else if left < 1.0 {
                        let x = p.x + (rand.next(100) - 50) as f32;
                        let y = p.y + (rand.next(100) - 50) as f32;
                        self.head_for(x, y, 0.5);
                    }
                }
            }
            (Some(HelicopterState::Searching), Some(p)) => {
                let f = &mut self.flight;
                f.search_time += time_delta;
                if f.hover_time + f.search_time > MAX_BOTHER_SECONDS {
                    self.state = Some(HelicopterState::Leaving);
                } else if p.visible {
                    f.time_since_chopper_saw_player = 0.0;
                    self.state = Some(HelicopterState::Hovering);
                } else if left < 1.0 {
                    let x = p.x + (rand.next(200) - 100) as f32;
                    let y = p.y + (rand.next(200) - 100) as f32;
                    self.head_for(x, y, 0.5);
                }
            }
            // setActive(true) before any target: the original's switch throws
            (None, _) => return told,
        }

        // updateRandChopperSound, addChopperSoundNow
        let f = &mut self.flight;
        f.time_since_chopper_sound += time_delta;
        if f.time_since_chopper_sound > f.time_to_next_chopper_sound {
            told.world_sound = Some((fastfloor(self.x), fastfloor(self.y)));
            f.time_since_chopper_sound = 0.0;
            f.time_to_next_chopper_sound = rand.next_float(
                TIME_TO_NEXT_CHOPPER_SOUND_MIN,
                TIME_TO_NEXT_CHOPPER_SOUND_MAX,
            );
        }
        let (dx, dy) = (f.move_.x * multiplier, f.move_.y * multiplier);
        let (tx, ty) = (f.target_x, f.target_y);
        if self.state != Some(HelicopterState::Leaving)
            && distance_to_squared(self.x + dx, self.y + dy, tx, ty)
                > distance_to_squared(self.x, self.y, tx, ty)
        {
            self.x = tx;
            self.y = ty;
        } else {
            self.x += dx;
            self.y += dy;
        }
        // checkMusicIntensityEvent
        told.overhead = player.is_some_and(|p| !p.dead && !p.deaf && self.distance_sq(p) <= 2500.0);
        told
    }

    /// zombie.iso.Helicopter.getDistanceToPlayerSq
    fn distance_sq(&self, p: &Quarry) -> f32 {
        distance_to_squared(self.x, self.y, p.x, p.y)
    }

    /// zombie.iso.Helicopter.activate
    fn activate(&mut self) {
        if !self.active {
            self.active = true;
            self.flight.time_since_chopper_sound = 0.0;
            self.flight.time_to_next_chopper_sound = 0.0;
        }
    }

    /// zombie.iso.Helicopter.deactivate; its sound stops in `HelicopterSound::stop`
    pub fn deactivate(&mut self) {
        self.active = false;
    }
}

impl HelicopterSound {
    /// zombie.iso.Helicopter.updateSound. `indoors`: `numPlayers == 1` and the player's square is not exterior
    pub fn update(
        &mut self,
        core: &mut SoundCore,
        listeners: i32,
        (x, y): (f32, f32),
        indoors: bool,
    ) {
        if listeners == 0 {
            return;
        }
        let Some(sound) = core.get_sound("Helicopter") else {
            return;
        };
        if core.sounds.arena[sound].clips.is_empty() {
            return;
        }
        if self.inst == 0 {
            let clip = core.random_clip(sound);
            if let Some(event) = clip.and_then(|c| core.clip(c).event_description) {
                let event = core.tables.named_event(event);
                core.fmod.studio_load_event_sample_data(event);
                self.inst = core.fmod.studio_system_create_event_instance(event);
            }
        }
        if self.inst == 0 {
            return;
        }
        let volume = 1.0 * core.sounds.arena[sound].get_user_volume(false);
        if volume != self.volume {
            core.fmod
                .studio_event_instance_set_volume(self.inst, volume);
            self.volume = volume;
        }
        core.fmod.studio_event_instance_3d(self.inst, x, y, 200.0);
        let occlusion = if indoors { 1.0 } else { 0.0 };
        if self.occlusion != occlusion {
            self.occlusion = occlusion;
            core.fmod.studio_event_instance_set_parameter_by_name(
                self.inst,
                "Occlusion",
                occlusion,
            );
        }
        if !self.started {
            core.fmod.studio_start_event(self.inst);
            self.started = true;
        }
    }

    /// The sound part of zombie.iso.Helicopter.deactivate
    pub fn stop(&mut self, core: &mut SoundCore) {
        if self.started {
            core.fmod.studio_event_instance_stop(self.inst, false);
            self.started = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;

    /// It flies in from 1000 squares away, bothers the player for a minute, and leaves; the sound that calls the
    /// zombies comes every 3 to 15 seconds, and the music only while it is overhead.
    #[test]
    fn it_comes_hovers_for_a_minute_and_leaves() {
        let mut rand = RandAbstract::new(Random::new(7));
        let mut p = Quarry {
            x: 8000.0,
            y: 9000.0,
            dead: false,
            deaf: false,
            exterior: true,
            visible: true,
        };
        let mut h = Helicopter::default();
        h.pick_random_target(Some(&p), &mut rand);
        assert!(h.active && (h.x, h.y) == (9000.0, 10000.0));
        let (mut states, mut calls, mut overhead) = (vec![], vec![], 0);
        let mut frames = 0;
        while h.active && frames < 100_000 {
            // thirty frames a second
            let told = h.update(Some(&p), 1.0 / 30.0, 1.0, &mut rand);
            if states.last() != Some(&(h.state, h.active)) {
                states.push((h.state, h.active));
            }
            // it goes for cover after ten seconds of it
            p.visible = h.flight.hover_time < 10.0;
            calls.extend(told.world_sound.map(|_| frames));
            overhead += i32::from(told.overhead);
            frames += 1;
        }
        use HelicopterState::*;
        let seen: Vec<_> = states.iter().map(|s| s.0.unwrap()).collect();
        assert_eq!(seen, [Arriving, Hovering, Searching, Leaving, Leaving]);
        assert!(!h.active && h.distance_sq(&p) >= 1_000_000.0);
        assert!(h.flight.hover_time + h.flight.search_time > 60.0);
        assert!(calls
            .windows(2)
            .all(|w| (90..=451).contains(&(w[1] - w[0]))));
        assert!(overhead > 300 && overhead < frames);

        // a dead player is left alone
        h.pick_random_target(Some(&p), &mut rand);
        p.dead = true;
        h.update(Some(&p), 1.0 / 30.0, 1.0, &mut rand);
        assert_eq!(h.state, Some(Leaving));
        h.pick_random_target(Some(&p), &mut rand);
        assert!(!h.active);
    }
}
