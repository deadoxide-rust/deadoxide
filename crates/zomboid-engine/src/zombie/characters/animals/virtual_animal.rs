//! zombie.characters.animals.VirtualAnimal: a group of animals away from the loaded chunks, with its place, its hours
//! and what it is doing (zombie.characters.animals.VirtualAnimalState; its updates are `animal_population.rs`).
use super::animal_data::AnimalEnv;
use super::animal_gene::Rand;
use super::iso_animal::{AnimalDefs, IsoAnimal};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// The classes of zombie.characters.animals.VirtualAnimalState
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualAnimalState {
    Eat,
    Follow,
    MoveFromEat,
    MoveFromSleep,
    MoveToEat,
    MoveToSleep,
    Sleep,
}

impl VirtualAnimalState {
    /// `state.getClass().getSimpleName()`
    pub fn simple_name(self) -> &'static str {
        match self {
            VirtualAnimalState::Eat => "StateEat",
            VirtualAnimalState::Follow => "StateFollow",
            VirtualAnimalState::MoveFromEat => "StateMoveFromEat",
            VirtualAnimalState::MoveFromSleep => "StateMoveFromSleep",
            VirtualAnimalState::MoveToEat => "StateMoveToEat",
            VirtualAnimalState::MoveToSleep => "StateMoveToSleep",
            VirtualAnimalState::Sleep => "StateSleep",
        }
    }
}

/// zombie.characters.animals.VirtualAnimal. Ownership restructured: `animals` holds their state, not the objects the
/// world drops when it makes them virtual.
#[derive(Clone, Debug)]
pub struct VirtualAnimal {
    pub animals: Vec<IsoAnimal>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub forward_direction: [f32; 2],
    pub state: Option<VirtualAnimalState>,
    pub move_forward_on_zone: bool,
    pub current_zone_action: Option<String>,
    pub next_rest_time: f64,
    pub next_eat_time: f64,
    pub id: f64,
    pub migration_group: Option<String>,
    pub speed: f32,
    pub time_to_eat: i32,
    pub time_to_sleep: i32,
    pub track_chance: i32,
    pub poop_chance: i32,
    pub broken_twigs_chance: i32,
    pub herb_graze_chance: i32,
    pub fur_chance: i32,
    pub flat_herb_chance: i32,
    pub wake_time: f64,
    pub eat_start_time: f64,
    pub sleep_period_start: Vec<i32>,
    pub sleep_period_end: Vec<i32>,
    pub eat_period_start: Vec<i32>,
    pub eat_period_end: Vec<i32>,
    pub debug_force_sleep: bool,
    pub debug_force_eat: bool,
    /// `zone.id`, (0, 0) for none
    pub zone: (i64, i64),
    pub removed: bool,
}

/// Whether the hour is inside one of the periods; `None` when the lists do not say (`isTimeToSleep`, `isTimeToEat`)
fn in_period(hour: i32, start: &[i32], end: &[i32]) -> Option<bool> {
    if start.is_empty() || end.is_empty() || start.len() != end.len() {
        return None;
    }
    for (&start, &end) in start.iter().zip(end) {
        // the original's second test, `hour >= end && hour < start`, is inside `start < end`: never true
        if start < end && hour >= start && hour < end {
            return Some(true);
        }
    }
    Some(false)
}

impl VirtualAnimal {
    /// zombie.characters.animals.VirtualAnimal()
    pub fn new(rand: &mut Rand) -> Self {
        VirtualAnimal {
            animals: Vec::new(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            forward_direction: [0.0, 0.0],
            state: None,
            move_forward_on_zone: rand.next_bool(2),
            current_zone_action: Some("Follow".into()),
            next_rest_time: -1.0,
            next_eat_time: -1.0,
            id: f64::from(rand.next(9_999_999)) + 100_000.0,
            migration_group: None,
            speed: 1.0,
            time_to_eat: 0,
            time_to_sleep: 0,
            track_chance: 200,
            poop_chance: 200,
            broken_twigs_chance: 200,
            herb_graze_chance: 200,
            fur_chance: 200,
            flat_herb_chance: 200,
            wake_time: 0.0,
            eat_start_time: 0.0,
            sleep_period_start: Vec::new(),
            sleep_period_end: Vec::new(),
            eat_period_start: Vec::new(),
            eat_period_end: Vec::new(),
            debug_force_sleep: false,
            debug_force_eat: false,
            zone: (0, 0),
            removed: false,
        }
    }

    /// The virtual animal zombie.characters.animals.AnimalPopulationManager.n_addAnimal and
    /// AnimalManagerWorker.saveRealAnimals make of one real animal; `forward` is its forward direction.
    pub fn of_real(animal: IsoAnimal, forward: [f32; 2], rand: &mut Rand) -> Self {
        let mut v = VirtualAnimal::new(rand);
        v.x = animal.x;
        v.y = animal.y;
        v.set_z(animal.z);
        v.move_forward_on_zone = animal.move_forward_on_zone;
        v.forward_direction = forward;
        v.id = animal.virtual_id;
        v.migration_group = animal.migration_group.clone();
        v.animals.push(animal);
        v
    }

    /// zombie.characters.animals.VirtualAnimal.setZ
    pub fn set_z(&mut self, z: f32) {
        self.z = crate::java::math_min_f32(31.0, crate::java::math_max_f32(-32.0, z));
    }

    /// zombie.characters.animals.VirtualAnimal.save
    pub fn save(&self, output: &mut ByteBufferWriter, now_millis: i64) {
        output.put_double(self.id);
        output.put_long(self.zone.0);
        output.put_long(self.zone.1);
        output.put_float(self.x);
        output.put_float(self.y);
        output.put_float(self.z);
        output.put_float(self.forward_direction[0]);
        output.put_float(self.forward_direction[1]);
        write_string(output, self.migration_group.as_deref());
        output.put_double(self.next_eat_time);
        output.put_double(self.next_rest_time);
        output.put_short(self.animals.len() as i16);
        for animal in &self.animals {
            // IsoObject.save(ByteBuffer, boolean): serialized
            animal.save(output, true, now_millis);
        }
    }

    /// `new VirtualAnimal()` and zombie.characters.animals.VirtualAnimal.load. A zone id no zone has is null in the
    /// original: `zone_exists` tells.
    pub fn load(
        input: &mut ByteBuffer,
        world_version: i32,
        zone_exists: impl Fn((i64, i64)) -> bool,
        defs: AnimalDefs,
        env: &AnimalEnv,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        let mut v = VirtualAnimal::new(rand);
        v.id = input.get_double()?;
        let zone = (input.get_long()?, input.get_long()?);
        v.zone = if zone_exists(zone) { zone } else { (0, 0) };
        v.x = input.get_float()?;
        v.y = input.get_float()?;
        v.z = input.get_float()?;
        v.forward_direction = [input.get_float()?, input.get_float()?];
        v.migration_group = Some(read_string(input)?);
        v.next_eat_time = input.get_double()?;
        v.next_rest_time = input.get_double()?;
        let count = input.get_short()?;
        for _ in 0..count {
            IsoAnimal::read_header(input)?;
            let mut animal = IsoAnimal::load(input, world_version, defs, env, rand)?;
            if !zone_exists(animal.animal_zone_id) {
                animal.animal_zone_id = (0, 0);
            }
            v.animals.push(animal);
        }
        Ok(v)
    }

    /// zombie.characters.animals.VirtualAnimal.isTimeToSleep
    pub fn is_time_to_sleep(&self, hour: i32, world_age_hours: f64) -> bool {
        self.debug_force_sleep
            || in_period(hour, &self.sleep_period_start, &self.sleep_period_end)
                .unwrap_or(world_age_hours > self.next_rest_time)
    }

    /// zombie.characters.animals.VirtualAnimal.isTimeToEat
    pub fn is_time_to_eat(&self, hour: i32, world_age_hours: f64) -> bool {
        self.debug_force_eat
            || in_period(hour, &self.eat_period_start, &self.eat_period_end)
                .unwrap_or(world_age_hours > self.next_eat_time)
    }

    /// zombie.characters.animals.VirtualAnimal.findAnimalById
    pub fn find_animal_by_id(&self, animal_id: i32) -> Option<&IsoAnimal> {
        self.animals.iter().find(|a| a.animal_id == animal_id)
    }

    /// zombie.characters.animals.VirtualAnimal.isEating
    pub fn is_eating(&self) -> bool {
        self.state == Some(VirtualAnimalState::Eat)
    }

    /// zombie.characters.animals.VirtualAnimal.isSleeping
    pub fn is_sleeping(&self) -> bool {
        self.state == Some(VirtualAnimalState::Sleep)
    }

    /// zombie.characters.animals.VirtualAnimal.forceWakeUp
    pub fn force_wake_up(&mut self) {
        self.wake_time = 0.0;
    }

    /// zombie.characters.animals.VirtualAnimal.forceStopEat
    pub fn force_stop_eat(&mut self) {
        self.eat_start_time = -100_000.0;
    }

    /// zombie.characters.animals.VirtualAnimal.getNextSleepPeriod
    pub fn get_next_sleep_period(&self, clock: &PeriodClock) -> String {
        let now = self.is_time_to_sleep(clock.hour, clock.world_age_hours);
        let (start, end) = (&self.sleep_period_start, &self.sleep_period_end);
        next_period(
            clock,
            now,
            self.debug_force_sleep,
            (start, end),
            self.next_rest_time,
        )
    }

    /// zombie.characters.animals.VirtualAnimal.getNextEatPeriod
    pub fn get_next_eat_period(&self, clock: &PeriodClock) -> String {
        let now = self.is_time_to_eat(clock.hour, clock.world_age_hours);
        let (start, end) = (&self.eat_period_start, &self.eat_period_end);
        next_period(
            clock,
            now,
            self.debug_force_eat,
            (start, end),
            self.next_eat_time,
        )
    }

    /// zombie.characters.animals.VirtualAnimal.getEndSleepPeriod
    pub fn get_end_sleep_period(&self, clock: &PeriodClock) -> String {
        let periods = (&self.sleep_period_start[..], &self.sleep_period_end[..]);
        end_period(clock, self.debug_force_sleep, periods)
    }

    /// zombie.characters.animals.VirtualAnimal.getEndEatPeriod
    pub fn get_end_eat_period(&self, clock: &PeriodClock) -> String {
        let periods = (&self.eat_period_start[..], &self.eat_period_end[..]);
        end_period(clock, self.debug_force_eat, periods)
    }
}

/// What the period texts read of GameTime
#[derive(Clone, Copy, Debug)]
pub struct PeriodClock {
    pub hour: i32,
    pub minutes: i32,
    pub world_age_hours: f64,
}

/// The shared body of getNextSleepPeriod and getNextEatPeriod
fn next_period(
    clock: &PeriodClock,
    now: bool,
    forced: bool,
    (starts, ends): (&[i32], &[i32]),
    next_time: f64,
) -> String {
    if now {
        return end_period(clock, forced, (starts, ends));
    }
    if starts.is_empty() || ends.is_empty() || starts.len() != ends.len() {
        let minutes = ((next_time - clock.world_age_hours) * 60.0).floor() as i32 + 1;
        return format!("in {} mins", minutes.max(0));
    }
    let mut period = 100_000;
    for &start in starts {
        let start = if start < clock.hour {
            start + 24
        } else {
            start
        };
        period = period.min(start - clock.hour);
    }
    format!("in {} mins", period * 60 - (clock.hour + clock.minutes))
}

/// The shared body of getEndSleepPeriod and getEndEatPeriod
fn end_period(clock: &PeriodClock, forced: bool, (starts, ends): (&[i32], &[i32])) -> String {
    if forced || starts.is_empty() || ends.is_empty() || starts.len() != ends.len() {
        return "now".into();
    }
    let mut period = 100_000;
    for &end in ends {
        if end > clock.hour && end - clock.hour < period {
            period = end - clock.hour;
        }
    }
    let minutes = period * 60 - (clock.hour + clock.minutes);
    format!("now, ends in {minutes} mins")
}
