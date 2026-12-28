//! zombie.ai.sadisticAIDirector.SleepingEvent and SleepingEventData in single player: falling asleep, the nightmare and
//! the waking up in a good or a bad bed. The character's state comes in as values; the caller (the Lua session) sets
//! `asleep`, the fades and the game speed.
//!
//! NOT PORTED: the zombies that break in (`spawnZombieIntruders`). They need `SleepingEvent.zombiesInvasion`, a static
//! that starts false and that nothing in the game sets, or `forceZombieEvent`, which only the debug menu passes.
use crate::java::JavaRandom;
use crate::zombie::characters::body_damage::body_part::BodyPart;
use crate::zombie::characters::stats::{CharacterStat, Stats};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.ai.sadisticAIDirector.SleepingEventData, without the window and the door of the zombies that break in
#[derive(Clone, Debug, PartialEq)]
pub struct SleepingEventData {
    pub force_wake_up_time: i32,
    pub zombies_intruders: bool,
    pub nightmare_wake_up: i32,
    pub raining: bool,
    pub was_raining_at_start: bool,
    pub rain_time_start_hours: f64,
    pub sleeping_time: f32,
    pub fast_wakeup: bool,
}

impl Default for SleepingEventData {
    fn default() -> Self {
        SleepingEventData {
            force_wake_up_time: -1,
            zombies_intruders: true,
            nightmare_wake_up: -1,
            raining: false,
            was_raining_at_start: false,
            rain_time_start_hours: -1.0,
            sleeping_time: 8.0,
            fast_wakeup: false,
        }
    }
}

impl SleepingEventData {
    /// zombie.ai.sadisticAIDirector.SleepingEventData.reset
    pub fn reset(&mut self) {
        *self = SleepingEventData {
            zombies_intruders: false,
            ..Default::default()
        };
    }
}

/// What falling asleep reads of the character and the world
#[derive(Clone, Debug, Default)]
pub struct FallAsleep<'a> {
    pub insomniac: bool,
    pub night_owl: bool,
    pub desensitized: bool,
    /// the levels of the moodles PAIN and STRESS
    pub pain: i32,
    pub stress: i32,
    pub bed_type: &'a str,
    pub sleeping_tablet_effect: f32,
    /// GameTime.getTimeOfDay and getWorldAgeHours
    pub time_of_day: f32,
    pub world_age_hours: f64,
    /// ClimateManager.isRaining and SleepingEvent.isExposedToPrecipitation
    pub raining: bool,
    pub exposed: bool,
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.setPlayerFallAsleep(chr, sleepingTime, false, forceNightmareEvent): the
/// character's `timeOfSleep` and `delayToActuallySleep`
pub fn set_player_fall_asleep<R: JavaRandom>(
    data: &mut SleepingEventData,
    chr: &FallAsleep,
    sleeping_time: i32,
    force_nightmare_event: bool,
    rand: &mut RandAbstract<R>,
) -> (f32, f32) {
    data.reset();
    if chr.raining && chr.exposed {
        data.raining = true;
        data.was_raining_at_start = true;
        data.rain_time_start_hours = chr.world_age_hours;
    }
    data.sleeping_time = sleeping_time as f32;
    let time_of_sleep = chr.time_of_day;
    let delay = do_delay_to_sleep(chr, rand);
    check_nightmare(data, chr, sleeping_time, rand);
    if force_nightmare_event {
        // the original throws the draw away
        rand.next_range(3, sleeping_time.wrapping_sub(2));
    }
    (time_of_sleep, delay)
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.doDelayToSleep
fn do_delay_to_sleep<R: JavaRandom>(chr: &FallAsleep, rand: &mut RandAbstract<R>) -> f32 {
    let mut delay = 0.3f32;
    if chr.insomniac {
        delay = 1.0;
    }
    if chr.pain > 0 {
        delay += 1.0 + chr.pain as f32 * 0.2;
    }
    if chr.stress > 0 {
        delay *= 1.2;
    }
    let bed = chr.bed_type;
    if bed.contains("averageBedPillow") {
        delay *= 1.0;
    }
    if bed == "badBed" {
        delay *= 1.3;
    } else if bed.contains("badBedPillow") {
        delay *= 1.25;
    } else if bed == "goodBed" {
        delay *= 0.8;
    } else if bed.contains("goodBedPillow") {
        delay *= 0.6;
    } else if bed == "floor" {
        delay *= 1.6;
    } else if bed == "floorPillow" {
        delay *= 1.45;
    }
    if chr.night_owl {
        delay *= 0.5;
    }
    if chr.sleeping_tablet_effect > 1000.0 {
        delay = 0.1;
    }
    if delay > 2.0 {
        delay = 2.0;
    }
    let final_delay = rand.next_float(0.0, delay);
    chr.time_of_day + final_delay
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.checkNightmare
fn check_nightmare<R: JavaRandom>(
    data: &mut SleepingEventData,
    chr: &FallAsleep,
    sleeping_time: i32,
    rand: &mut RandAbstract<R>,
) {
    if sleeping_time >= 3 {
        let mut base_chance = 5;
        if chr.desensitized {
            base_chance += 5;
        }
        base_chance += chr.stress * 10;
        if rand.next(100) < base_chance {
            data.nightmare_wake_up = rand.next_range(3, sleeping_time - 2);
        }
    }
}

/// Why SleepingEvent.update wakes the character up
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woken {
    /// SoundManager.setMusicWakeState "WakeZombies"
    Zombies,
    /// "WakeNightmare"
    Nightmare,
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.update up to its two `wakeUp`s: the fright. After a `Some` the caller wakes
/// the character up: `wake_up` resets the data, so none of the original's next tests can be true.
pub fn update(data: &mut SleepingEventData, stats: &mut Stats, asleep_time: f32) -> Option<Woken> {
    let why = if stats.last_very_close_zombies > 0 {
        Woken::Zombies
    } else if data.nightmare_wake_up == asleep_time as i32 {
        Woken::Nightmare
    } else {
        return None;
    };
    stats.add(CharacterStat::Panic, 70.0);
    stats.add(CharacterStat::Stress, 0.5);
    data.fast_wakeup = true;
    Some(why)
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.updateRain. The ten minutes of rain after which something was to happen
/// have an empty body in the original.
pub fn update_rain(
    data: &mut SleepingEventData,
    raining: bool,
    exposed: bool,
    world_age_hours: f64,
) {
    if !raining {
        data.raining = false;
        data.was_raining_at_start = false;
        data.rain_time_start_hours = -1.0;
    } else if exposed {
        if !data.was_raining_at_start && !data.raining {
            data.rain_time_start_hours = world_age_hours;
        }
        data.raining = true;
    }
}

/// zombie.ai.sadisticAIDirector.SleepingEvent.wakeUp from the save on: what the bed did to the body
pub fn wake_up<R: JavaRandom>(
    data: &mut SleepingEventData,
    bed_type: &str,
    stats: &mut Stats,
    neck: &mut BodyPart,
    rand: &mut RandAbstract<R>,
) {
    let sleeping_time_delta = data.sleeping_time / 8.0;
    let mut stiff_neck =
        |rand: &mut RandAbstract<R>, one_in, damage: (f32, f32), pain: (f32, f32)| {
            if rand.next(one_in) == 0 {
                neck.reduce_health(rand.next_float(damage.0, damage.1));
                neck.additional_pain =
                    neck.get_additional_pain(false) + rand.next_float(pain.0, pain.1);
            }
        };
    let mut fatigue = |rand: &mut RandAbstract<R>, min, max| {
        stats.add(
            CharacterStat::Fatigue,
            rand.next_float(min, max) * sleeping_time_delta,
        );
    };
    match bed_type {
        "goodBed" | "goodBedPillow" => {
            stats.remove(
                CharacterStat::Fatigue,
                rand.next_float(0.05, 0.12) * sleeping_time_delta,
            );
        }
        "badBed" => {
            fatigue(rand, 0.1, 0.2);
            stiff_neck(rand, 5, (5.0, 15.0), (30.0, 50.0));
        }
        "badBedPillow" => {
            fatigue(rand, 0.1, 0.2);
            stiff_neck(rand, 10, (2.5, 7.5), (15.0, 25.0));
        }
        "floor" => {
            fatigue(rand, 0.15, 0.25);
            stiff_neck(rand, 5, (10.0, 20.0), (30.0, 50.0));
        }
        "floorPillow" => {
            fatigue(rand, 0.15, 0.25);
            stiff_neck(rand, 10, (5.0, 10.0), (15.0, 25.0));
        }
        "averageBedPillow" => stiff_neck(rand, 20, (1.5, 6.0), (5.0, 15.0)),
        _ => stiff_neck(rand, 10, (3.0, 12.0), (10.0, 30.0)),
    }
    data.reset();
}

/// The hours of the clock zombie.characters.IsoPlayer.processWakingUp tests: whether the character wakes up at this
/// frame. `force_wake_up` is IsoGameCharacter.forceWakeUp.
pub fn is_waking_up(
    force_wake_up_time: &mut f32,
    mut time_of_day: f32,
    mut last_time_of_day: f32,
    asleep_time: f32,
    force_wake_up: bool,
) -> bool {
    if *force_wake_up_time == 0.0 {
        *force_wake_up_time = 9.0;
    }
    if last_time_of_day > time_of_day {
        if last_time_of_day < *force_wake_up_time {
            time_of_day += 24.0;
        } else {
            last_time_of_day -= 24.0;
        }
    }
    (time_of_day >= *force_wake_up_time && last_time_of_day < *force_wake_up_time)
        || asleep_time > 16.0
        || force_wake_up
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alarm_works_over_midnight() {
        let awake = |mut at, now, last| is_waking_up(&mut at, now, last, 1.0, false);
        assert!(awake(7.0, 7.01, 6.99));
        assert!(!awake(7.0, 6.99, 6.9));
        assert!(!awake(7.0, 0.01, 23.99));
        // the hour is passed in the same step as midnight
        assert!(awake(0.005, 0.01, 23.99));
        assert!(awake(23.995, 0.01, 23.99));
        // midnight sharp is taken for "no hour": 9
        assert!(!awake(0.0, 0.01, 23.99));
        assert!(awake(0.0, 9.0, 8.99));
        assert!(is_waking_up(&mut 7.0, 3.0, 2.9, 16.1, false));
        assert!(is_waking_up(&mut 7.0, 3.0, 2.9, 1.0, true));
    }
}
