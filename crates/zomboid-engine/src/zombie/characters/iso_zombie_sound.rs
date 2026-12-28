//! Ordinary single-player non-repeating WorldSoundManager / RespondToSound.
//! Native footstep events already contain the original noise RNG result.
//! The caller supplies resident room identity and LOS, and owns path requests.
use super::super::player_controller::PlayerFootstep;
use crate::{
    java::JavaRandom,
    zombie::{
        core::{math::pz_math, random::rand_abstract::RandAbstract},
        pathfind::path_find_behavior2::Goal,
    },
};

/// A loaded square's room identity. None from the callback means unloaded,
/// not outdoors; Outdoor is the original null room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundRoom {
    Outdoor,
    Room(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldSound {
    pub source: u64,
    pub position: [i32; 3],
    pub radius: i32,
    pub volume: i32,
    pub life: i32,
    pub source_is_player: bool,
    /// `zombieIgnoreDist`: a zombie this near on the same level does not go to it
    pub zombie_ignore_dist: f32,
    /// `stressMod` of a sound with `stresshumans`
    pub stress_mod: Option<f32>,
    chunks: [i32; 4],
}

#[derive(Default, Debug)]
pub struct WorldSounds {
    sounds: Vec<WorldSound>,
    population_forwarding: bool,
    population_events: Vec<[i32; 4]>,
}

/// WorldSoundManager.getHearingMultiplier(int).
pub fn hearing_multiplier(hearing: i32) -> f32 {
    match hearing {
        1 => 3.0,
        3 => 0.45,
        _ => 1.0,
    }
}

impl WorldSounds {
    /// ZombiePopulationManager.addWorldSound consumes each qualifying event
    /// exactly once, independently of the resident sound's 16-update life.
    pub fn enable_population_forwarding(&mut self) {
        self.population_forwarding = true;
    }
    pub fn take_population_events(&mut self) -> Vec<[i32; 4]> {
        std::mem::take(&mut self.population_events)
    }

    /// Ordinary local player sound (non-repeating, stressZombies flag).
    /// source is the stable identity of the local player, not the event ID.
    pub fn add_player_sound(
        &mut self,
        source: u64,
        position: [i32; 3],
        radius: i32,
        volume: i32,
        lore_hearing: i32,
    ) {
        self.add_sound(source, position, radius, volume, lore_hearing, true);
    }

    /// WorldSoundManager.addSound(source, x, y, z, radius, volume); `source_is_player`: the source is an IsoPlayer.
    pub fn add_sound(
        &mut self,
        source: u64,
        position: [i32; 3],
        radius: i32,
        volume: i32,
        lore_hearing: i32,
        source_is_player: bool,
    ) {
        if radius <= 0 {
            return;
        }
        let h = match lore_hearing {
            4 => 1,
            5 => 2,
            h => h,
        };
        let r = (radius as f32 * hearing_multiplier(h).max(1.0)).ceil() as i32;
        let [x, y, _] = position;
        if self.population_forwarding && radius >= 50 {
            let native_hearing = match lore_hearing {
                4 | 5 => 2,
                h => h,
            };
            self.population_events.push([
                x,
                y,
                (radius as f32 * hearing_multiplier(native_hearing)).ceil() as i32,
                volume,
            ]);
        }
        // Java integer division truncates toward zero. End bounds exclusive.
        let chunks = [
            (x - r) / 8,
            ((x as f32 + r as f32) / 8.0).ceil() as i32,
            (y - r) / 8,
            ((y as f32 + r as f32) / 8.0).ceil() as i32,
        ];
        self.sounds.push(WorldSound {
            source,
            position,
            radius,
            volume,
            life: 16,
            source_is_player,
            zombie_ignore_dist: 0.0,
            stress_mod: None,
            chunks,
        });
    }
    /// WorldSoundManager.addSound(source, x, y, z, radius, volume, true, zombieIgnoreDist, stressMod)
    pub fn add_stressing_sound(
        &mut self,
        (source, position): (u64, [i32; 3]),
        (radius, volume): (i32, i32),
        (zombie_ignore_dist, stress_mod): (f32, f32),
        lore_hearing: i32,
    ) {
        self.add_sound(source, position, radius, volume, lore_hearing, false);
        if let Some(s) = self.sounds.last_mut().filter(|_| radius > 0) {
            s.zombie_ignore_dist = zombie_ignore_dist;
            s.stress_mod = Some(stress_mod);
        }
    }
    /// zombie.WorldSoundManager.getStressFromSounds(int, int, int)
    pub fn stress_from_sounds(&self, x: i32, y: i32) -> f32 {
        let mut ret = 0.0f32;
        for s in &self.sounds {
            let Some(stress_mod) = s.stress_mod else {
                continue;
            };
            // IsoUtils.DistanceManhatten
            let dist =
                (x as f32 - s.position[0] as f32).abs() + (y as f32 - s.position[1] as f32).abs();
            let delta = 1.0f32 - dist / s.radius as f32;
            if delta > 0.0f32 {
                ret += delta.min(1.0f32) * stress_mod;
            }
        }
        ret
    }

    pub fn add_footstep(&mut self, event: &PlayerFootstep, lore_hearing: i32) {
        if let Some(radius) = event.world_sound_radius {
            let (x, y, z) = event.position;
            self.add_player_sound(1, [x, y, z], radius, radius, lore_hearing);
        }
    }

    /// IngameState calls WorldSoundManager.update before character updates.
    /// A sound is removed on the update AFTER life reached zero.
    pub fn update(&mut self) {
        self.sounds.retain(|s| s.life > 0);
        for s in &mut self.sounds {
            s.life -= 1;
        }
    }

    pub fn sounds(&self) -> &[WorldSound] {
        &self.sounds
    }

    fn in_chunk(&self, p: [i32; 3]) -> impl Iterator<Item = &WorldSound> {
        let x = p[0].div_euclid(8);
        let y = p[1].div_euclid(8);
        self.sounds.iter().filter(move |s| {
            x >= s.chunks[0] && x < s.chunks[1] && y >= s.chunks[2] && y < s.chunks[3]
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HearingFacts {
    pub position: [f32; 3],
    pub forward: [f32; 2],
    pub hearing: i32,
    pub lore_hearing: i32,
    /// getWornItemsHearingMultiplier, reciprocal of the original modifier.
    pub worn_hearing_multiplier: f32,
    pub rain: f32,
    pub fog: f32,
    pub thirty_fps_multiplier: f32,
    pub time_since_seen_flesh: f32,
    pub time_since_respond_to_sound: f32,
    pub has_square: bool,
    pub ordinary_active: bool,
    pub moving_path: bool,
    pub path_goal: Goal,
    pub path_target: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HearingOutcome {
    pub path_to_sound: Option<[i32; 3]>,
    pub turn_alerted: Option<[i32; 2]>,
    pub last_heard: Option<[i32; 3]>,
    pub reset_response_timer: bool,
    pub allow_repath_delay: Option<f32>,
    /// Blocked LOS branch requires Java Math.random's separate generator.
    /// The supplied callback must provide that independent random stream.
    pub blocked_offset: Option<[i32; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HearingState {
    pub sound_source_target: Option<u64>,
    pub sound_attract: f32,
    pub sound_attract_timeout: f32,
    pub sound_react_delay: f32,
    pub delayed_sound: Option<[i32; 3]>,
    pub sound_source_is_player: bool,
    pub last_heard: Option<[i32; 3]>,
}

fn attraction(
    s: &WorldSound,
    pos: [f32; 3],
    square: [i32; 3],
    f: &HearingFacts,
    room: &impl Fn([i32; 3]) -> Option<SoundRoom>,
) -> f32 {
    let dx = pos[0] - s.position[0] as f32;
    let dy = pos[1] - s.position[1] as f32;
    let dz = pos[2] * 3.0 - s.position[2] as f32 * 3.0;
    // IsoUtils.DistanceToSquared: float subtraction, Math.pow in double,
    // then narrow the sum to float.
    let (dx, dy, dz) = (f64::from(dx), f64::from(dy), f64::from(dz));
    let dist = (dx * dx + dy * dy + dz * dz) as f32;
    // IsoGameCharacter.getWeatherHearingMultiplier.
    let weather = (1.0 - f.rain * 0.33) - f.fog * 0.1;
    let radius =
        s.radius as f32 * (hearing_multiplier(f.hearing) * f.worn_hearing_multiplier * weather);
    let r2 = radius * radius;
    if r2 == 0.0 || dist > r2 {
        return 0.0;
    }
    if dist < s.zombie_ignore_dist * s.zombie_ignore_dist && pos[2] == s.position[2] as f32 {
        return 0.0;
    }
    let mut delta = dist / r2;
    if let (Some(a), Some(b)) = (room(s.position), room(square)) {
        if a != b {
            delta *= 1.2;
            if a == SoundRoom::Outdoor || b == SoundRoom::Outdoor {
                delta *= 1.4;
            }
        }
    }
    s.volume as f32 * pz_math::clamp_01(1.0 - delta)
}

/// IsoUtils.isSimilarDirection: two normalized opposite vectors, sum length < .5.
fn similar(pos: [f32; 3], a: [f32; 2], b: [f32; 2]) -> bool {
    let norm = |x: f32, y: f32| {
        let inv = 1.0 / (x * x + y * y).sqrt();
        [x * inv, y * inv]
    };
    let a = norm(a[0] - pos[0], a[1] - pos[1]);
    let b = norm(pos[0] - b[0], pos[1] - b[1]);
    let x = a[0] + b[0];
    let y = a[1] + b[1];
    (x * x + y * y).sqrt() < 0.5
}

impl HearingState {
    /// IsoZombie.RespondToSound, ordinary non-repeating player sounds.
    /// `math_random` is independent of Rand, like java.lang.Math.random().
    /// Output is a real pathToSound request, not a target or direct lunge.
    pub fn respond<R: JavaRandom>(
        &mut self,
        world: &WorldSounds,
        rand: &mut RandAbstract<R>,
        f: HearingFacts,
        room: impl Fn([i32; 3]) -> Option<SoundRoom>,
        line_clear: impl Fn([i32; 3], [i32; 3]) -> bool,
        mut math_random: impl FnMut() -> f64,
    ) -> HearingOutcome {
        let mut out = HearingOutcome::default();
        if !f.moving_path {
            self.last_heard = None;
        }
        if !f.ordinary_active
            || !f.has_square
            || f.time_since_seen_flesh <= 240.0
            || f.time_since_respond_to_sound <= 5.0
        {
            return out;
        }
        if self.sound_react_delay > 0.0 {
            self.sound_react_delay = (self.sound_react_delay - f.thirty_fps_multiplier).max(0.0);
            if self.sound_react_delay > 0.0 {
                return out;
            }
        }
        let sq = f.position.map(pz_math::fastfloor);
        let mut chosen = self
            .sound_source_target
            .and_then(|source| world.in_chunk(sq).find(|s| s.source == source));
        let mut attract = chosen.map_or(0.0, |s| attraction(s, f.position, sq, &f, &room));
        if attract <= 0.0 {
            chosen = None;
        }
        if chosen.is_some() {
            self.sound_attract = attract;
            self.sound_attract_timeout = 60.0;
        } else if self.sound_attract_timeout > 0.0 {
            self.sound_attract_timeout =
                (self.sound_attract_timeout - f.thirty_fps_multiplier).max(0.0);
        }
        let mut biggest = None;
        let mut biggest_attract = -1000000.0;
        for s in world.in_chunk(sq) {
            let a = attraction(s, sq.map(|v| v as f32), sq, &f, &room);
            if a > 0.0 && a > biggest_attract {
                biggest = Some(s);
                biggest_attract = a;
            }
        }
        if biggest.is_some()
            && (self.sound_attract_timeout == 0.0 || self.sound_attract * 2.0 < biggest_attract)
        {
            chosen = biggest;
            attract = biggest_attract;
        }
        if let Some(s) = chosen {
            self.sound_attract = attract;
            self.sound_source_target = Some(s.source);
            self.sound_react_delay = rand.next_range(0, 16) as f32;
            self.delayed_sound = Some(s.position);
            self.sound_source_is_player = s.source_is_player;
        }
        if self.sound_react_delay != 0.0 {
            return out;
        }
        let Some(mut sound) = self.delayed_sound.take() else {
            return out;
        };
        let dist = ((f.position[0] - sound[0] as f32).abs()
            + (f.position[1] - sound[1] as f32).abs())
            / 2.5;
        sound[0] += rand.next_range((-dist) as i32, dist as i32);
        sound[1] += rand.next_range((-dist) as i32, dist as i32);
        let sound_xy = [sound[0] as f32, sound[1] as f32];
        let path_existing = f.moving_path && matches!(f.path_goal, Goal::Location | Goal::Sound);
        if path_existing {
            if similar(f.position, sound_xy, [f.path_target[0], f.path_target[1]]) {
                return out;
            }
            out.turn_alerted = Some([sound[0], sound[1]]);
        } else {
            if f.time_since_respond_to_sound < 60.0 {
                return out;
            }
            if !similar(
                f.position,
                sound_xy,
                [f.position[0] + f.forward[0], f.position[1] + f.forward[1]],
            ) {
                out.turn_alerted = Some([sound[0], sound[1]]);
            }
        }
        let mut last = sound;
        if !path_existing && !line_clear(sq, sound) {
            let mut offset = if f.rain > 0.5 { 5 } else { 2 };
            if f.lore_hearing == 1 {
                offset -= 2;
            }
            if f.lore_hearing == 3 {
                offset += 2;
            }
            let offset = offset.clamp(2, 10);
            let dx = -offset + (math_random() * f64::from(offset * 2 + 1)) as i32;
            let dy = -offset + (math_random() * f64::from(offset * 2 + 1)) as i32;
            sound[0] += dx;
            sound[1] += dy;
            // Java adds heardX/Y AGAIN to the path target in setLastHeardSound.
            last = [sound[0] + dx, sound[1] + dy, sound[2]];
            out.blocked_offset = Some([dx, dy]);
        }
        self.last_heard = Some(last);
        out.last_heard = Some(last);
        out.path_to_sound = Some(sound);
        out.allow_repath_delay = Some(120.0);
        out.reset_response_timer = true;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    struct Scripted(VecDeque<(i32, i32)>);
    impl JavaRandom for Scripted {
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            let (expected, value) = self.0.pop_front().expect("unexpected hearing draw");
            assert_eq!(bound, expected);
            value
        }
        fn next_float(&mut self) -> f32 {
            panic!("ordinary sound uses integer Rand draws")
        }
    }
    fn facts() -> HearingFacts {
        HearingFacts {
            position: [0.0, 0.0, 0.0],
            forward: [1.0, 0.0],
            hearing: 2,
            lore_hearing: 2,
            worn_hearing_multiplier: 1.0,
            rain: 0.0,
            fog: 0.0,
            thirty_fps_multiplier: 1.0,
            time_since_seen_flesh: 1000.0,
            time_since_respond_to_sound: 1000.0,
            has_square: true,
            ordinary_active: true,
            moving_path: false,
            path_goal: Goal::None,
            path_target: [0.0; 3],
        }
    }
    fn respond(
        state: &mut HearingState,
        world: &WorldSounds,
        f: HearingFacts,
        draws: &[(i32, i32)],
        clear: bool,
    ) -> HearingOutcome {
        let mut r = RandAbstract::new(Scripted(draws.iter().copied().collect()));
        let mut math = [0.0, 0.999].into_iter();
        let o = state.respond(
            world,
            &mut r,
            f,
            |_| Some(SoundRoom::Outdoor),
            |_, _| clear,
            || math.next().expect("unexpected Math.random"),
        );
        assert!(r.rand.0.is_empty());
        o
    }
    #[test]
    fn native_footsteps_only_publish_admitted_noise_and_expire() {
        let mut w = WorldSounds::default();
        let mut step = PlayerFootstep {
            kind: "walk".into(),
            position: (6, 0, 0),
            volume: 0.5,
            world_sound_radius: None,
        };
        w.add_footstep(&step, 2);
        assert!(w.sounds().is_empty());
        step.world_sound_radius = Some(10);
        w.add_footstep(&step, 2);
        assert_eq!(w.sounds()[0].life, 16);
        assert_eq!(w.sounds()[0].volume, 10);
        for _ in 0..16 {
            w.update();
        }
        assert_eq!(w.sounds()[0].life, 0);
        w.update();
        assert!(w.sounds().is_empty());
    }
    #[test]
    fn actual_weather_room_and_hearing_attraction() {
        let mut w = WorldSounds::default();
        w.add_player_sound(1, [6, 0, 0], 10, 10, 2);
        let s = &w.sounds()[0];
        let f = facts();
        let a = attraction(s, f.position, [0; 3], &f, &|_| Some(SoundRoom::Outdoor));
        assert!((a - 6.4).abs() < 0.00001);
        let a = attraction(s, f.position, [0; 3], &f, &|p| {
            Some(if p[0] == 6 {
                SoundRoom::Room(1)
            } else {
                SoundRoom::Outdoor
            })
        });
        assert!((a - 3.952).abs() < 0.00001);
        let a = attraction(
            s,
            f.position,
            [0; 3],
            &HearingFacts { hearing: 3, ..f },
            &|_| Some(SoundRoom::Outdoor),
        );
        assert_eq!(a, 0.0);
        let a = attraction(
            s,
            f.position,
            [0; 3],
            &HearingFacts {
                rain: 1.0,
                fog: 1.0,
                ..f
            },
            &|_| Some(SoundRoom::Outdoor),
        );
        assert_eq!(a, 0.0);
    }
    #[test]
    fn reaction_delay_and_recent_flesh_gate() {
        let mut w = WorldSounds::default();
        w.add_player_sound(1, [6, 0, 0], 10, 10, 2);
        let mut s = HearingState::default();
        let f = facts();
        assert_eq!(
            respond(
                &mut s,
                &w,
                HearingFacts {
                    time_since_seen_flesh: 240.0,
                    ..f
                },
                &[],
                true
            ),
            HearingOutcome::default()
        );
        assert_eq!(
            respond(&mut s, &w, f, &[(16, 2)], true),
            HearingOutcome::default()
        );
        assert_eq!(s.delayed_sound, Some([6, 0, 0]));
        assert_eq!(s.sound_react_delay, 2.0);
        let empty = WorldSounds::default();
        assert_eq!(
            respond(&mut s, &empty, f, &[], true),
            HearingOutcome::default()
        );
        let o = respond(&mut s, &empty, f, &[(4, 2), (4, 2)], true);
        assert_eq!(o.path_to_sound, Some([6, 0, 0]));
        assert_eq!(o.last_heard, o.path_to_sound);
        assert!(o.reset_response_timer);
        assert_eq!(o.allow_repath_delay, Some(120.0));
        assert!(o.turn_alerted.is_none());
    }
    #[test]
    fn blocked_sound_offset_uses_independent_math_random() {
        let mut w = WorldSounds::default();
        w.add_player_sound(1, [6, 0, 0], 20, 20, 2);
        let mut s = HearingState::default();
        let f = HearingFacts {
            rain: 0.6,
            lore_hearing: 3,
            ..facts()
        };
        let o = respond(&mut s, &w, f, &[(16, 0), (4, 2), (4, 2)], false);
        assert_eq!(o.blocked_offset, Some([-7, 7]));
        assert_eq!(o.path_to_sound, Some([-1, 7, 0]));
        assert_eq!(o.last_heard, Some([-8, 14, 0]));
    }
    #[test]
    fn existing_sound_path_same_direction_does_not_repath() {
        let mut w = WorldSounds::default();
        w.add_player_sound(1, [6, 0, 0], 10, 10, 2);
        let mut s = HearingState::default();
        let f = HearingFacts {
            moving_path: true,
            path_goal: Goal::Sound,
            path_target: [9.5, 0.0, 0.0],
            ..facts()
        };
        let o = respond(&mut s, &w, f, &[(16, 0), (4, 2), (4, 2)], true);
        assert!(o.path_to_sound.is_none() && !o.reset_response_timer);
    }
}
