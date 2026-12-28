//! zombie.characters.BodyDamage.Fitness: muscle stiffness and exercise regularity, as a save stores them.
use std::collections::BTreeMap;

use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// zombie.characters.BodyDamage.Fitness, the saved maps (HashMaps in the original; ordered here). `load` adds to the
/// maps of a fresh Fitness.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fitness {
    pub stiffness_inc_map: BTreeMap<String, f32>,
    pub stiffness_timer_map: BTreeMap<String, i32>,
    pub regularity_map: BTreeMap<String, f32>,
    pub bodypart_to_inc_stiffness: Vec<String>,
    pub exe_timer: BTreeMap<String, i64>,
    /// `lastUpdate`; None: -1
    last_update: Option<i32>,
}

/// zombie.characters.BodyDamage.Fitness.FitnessExercise
#[derive(Clone, Debug, PartialEq)]
pub struct FitnessExercise {
    pub r#type: Option<String>,
    /// `metabolics == Metabolics.FitnessHeavy`
    pub heavy: bool,
    pub stiffness_inc: Vec<String>,
    pub xp_modifier: f32,
}

impl FitnessExercise {
    /// zombie.characters.BodyDamage.Fitness.incStats: the Strength and the Fitness experience of one repetition.
    pub fn experience(&self, strength_level: i32, fitness_level: i32) -> (f32, f32) {
        let (mut str, mut fit) = (0.0f32, 0.0f32);
        for bodypart in &self.stiffness_inc {
            match bodypart.as_str() {
                "arms" => str += 4.0,
                "chest" => str += 2.0,
                "legs" => fit += 4.0,
                "abs" => fit += 2.0,
                _ => {}
            }
        }
        // int divisions, as written
        if strength_level > 5 {
            str *= (1 + (strength_level - 5) / 10) as f32;
        }
        if fitness_level > 5 {
            fit *= (1 + (fitness_level - 5) / 10) as f32;
        }
        (str * self.xp_modifier, fit * self.xp_modifier)
    }
}

/// zombie.characters.BodyDamage.Fitness.increasePain: the body parts (BodyPartType indexes) a name stands for, each
/// gets 2.5 more stiffness.
pub fn painful_parts(bodypart: &str) -> std::ops::RangeInclusive<usize> {
    use super::body_part_type as t;
    match bodypart {
        "arms" => t::FORE_ARM_L..=t::UPPER_ARM_R,
        "legs" => t::UPPER_LEG_L..=t::LOWER_LEG_R,
        "chest" => t::TORSO_UPPER..=t::TORSO_UPPER,
        "abs" => t::TORSO_LOWER..=t::TORSO_LOWER,
        #[allow(clippy::reversed_empty_ranges)]
        _ => 1..=0,
    }
}

impl Fitness {
    /// zombie.characters.BodyDamage.Fitness.update, once per ten game minutes (`current_min`: getMinutes() / 10).
    /// `now`: the calendar's milliseconds. The names of the body parts whose pain it increases, in order.
    pub fn update(&mut self, current_min: i32, now: i64) -> Vec<String> {
        let mut pain = Vec::new();
        if *self.last_update.get_or_insert(current_min) == current_min {
            return pain;
        }
        self.last_update = Some(current_min);
        // decreaseRegularity
        for (exe, value) in &mut self.regularity_map {
            if self
                .exe_timer
                .get(exe)
                .is_some_and(|t| now - t > 86_400_000)
            {
                *value -= 0.002f32;
            }
        }
        let keys: Vec<String> = self.stiffness_timer_map.keys().cloned().collect();
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        for i in crate::java::hash_map_order(&refs) {
            let Some(timer) = self.stiffness_timer_map.get_mut(&keys[i]) else {
                continue;
            };
            *timer -= 1;
            if *timer <= 0 {
                self.stiffness_timer_map.remove(&keys[i]);
                self.bodypart_to_inc_stiffness.push(keys[i].clone());
            }
        }
        let mut i = 0;
        while i < self.bodypart_to_inc_stiffness.len() {
            let part = self.bodypart_to_inc_stiffness[i].clone();
            let Some(left) = self.stiffness_inc_map.get_mut(&part) else {
                return pain;
            };
            *left -= 1.0;
            let done = *left <= 0.0;
            pain.push(part.clone());
            if done {
                self.bodypart_to_inc_stiffness.remove(i);
                self.stiffness_inc_map.remove(&part);
            } else {
                i += 1;
            }
        }
        pain
    }

    /// zombie.characters.BodyDamage.Fitness.getRegularity
    pub fn get_regularity(&self, exe: &str) -> f32 {
        self.regularity_map.get(exe).copied().unwrap_or(0.0)
    }

    /// zombie.characters.BodyDamage.Fitness.incRegularity
    pub fn inc_regularity(&mut self, exe: &str, fitness_level: i32) {
        use crate::java_fdlibm::log;
        let inc_log = log(f64::from(fitness_level as f32 / 5.0f32 + 4.0f32));
        let base_inc = (f64::from(0.08f32) * (log(5.0) / inc_log)) as f32;
        let result = (self.get_regularity(exe) + base_inc).clamp(0.0, 100.0);
        self.regularity_map.insert(exe.to_string(), result);
    }

    /// zombie.characters.BodyDamage.Fitness.reduceEndurance: what one repetition takes.
    pub fn endurance_cost(&self, exe: &str, heavy: bool, heavy_load: i32) -> f32 {
        use crate::java_fdlibm::log;
        let inc_log = log(f64::from(self.get_regularity(exe) / 50.0f32 + 50.0f32));
        let mut base_red = (f64::from(0.015f32) * (inc_log / log(51.0))) as f32;
        if heavy {
            base_red *= 1.3f32;
        }
        base_red * (1 + heavy_load / 3) as f32
    }

    /// zombie.characters.BodyDamage.Fitness.incFutureStiffness
    pub fn inc_future_stiffness(&mut self, exe: &str, e: &FitnessExercise, tired: i32) {
        let reg = self.get_regularity(exe);
        for part in &e.stiffness_inc {
            if !self.stiffness_timer_map.contains_key(part)
                && !self.bodypart_to_inc_stiffness.contains(part)
            {
                self.stiffness_timer_map.insert(part.clone(), 72);
            }
            let mut base_red = 0.5f32 * ((120.0f32 - reg) / 170.0f32);
            if e.heavy {
                base_red *= 1.3f32;
            }
            base_red *= (1 + tired / 3) as f32;
            let current = self.stiffness_inc_map.get(part).copied().unwrap_or(0.0);
            let current = (current + base_red).min(150.0);
            self.stiffness_inc_map.insert(part.clone(), current);
        }
    }

    /// zombie.characters.BodyDamage.Fitness.save: five collections in field order, with the original HashMap
    /// iteration order for each keyed collection.
    pub fn save(&self, output: &mut ByteBufferWriter) {
        fn ordered<T>(map: &BTreeMap<String, T>) -> Vec<(&String, &T)> {
            let entries: Vec<_> = map.iter().collect();
            let keys: Vec<_> = entries.iter().map(|(key, _)| key.as_str()).collect();
            crate::java::hash_map_order(&keys)
                .into_iter()
                .map(|index| entries[index])
                .collect()
        }
        output.put_int(self.stiffness_inc_map.len() as i32);
        for (key, value) in ordered(&self.stiffness_inc_map) {
            write_string(output, Some(key));
            output.put_float(*value);
        }
        output.put_int(self.stiffness_timer_map.len() as i32);
        for (key, value) in ordered(&self.stiffness_timer_map) {
            write_string(output, Some(key));
            output.put_int(*value);
        }
        output.put_int(self.regularity_map.len() as i32);
        for (key, value) in ordered(&self.regularity_map) {
            write_string(output, Some(key));
            output.put_float(*value);
        }
        output.put_int(self.bodypart_to_inc_stiffness.len() as i32);
        for name in &self.bodypart_to_inc_stiffness {
            write_string(output, Some(name));
        }
        output.put_int(self.exe_timer.len() as i32);
        for (key, value) in ordered(&self.exe_timer) {
            write_string(output, Some(key));
            output.put_long(*value);
        }
    }

    /// zombie.characters.BodyDamage.Fitness.load
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut f = Fitness::default();
        for _ in 0..b.get_int()? {
            let k = read_string(b)?;
            f.stiffness_inc_map.insert(k, b.get_float()?);
        }
        for _ in 0..b.get_int()? {
            let k = read_string(b)?;
            f.stiffness_timer_map.insert(k, b.get_int()?);
        }
        for _ in 0..b.get_int()? {
            let k = read_string(b)?;
            f.regularity_map.insert(k, b.get_float()?);
        }
        for _ in 0..b.get_int()? {
            f.bodypart_to_inc_stiffness.push(read_string(b)?);
        }
        for _ in 0..b.get_int()? {
            let k = read_string(b)?;
            f.exe_timer.insert(k, b.get_long()?);
        }
        Ok(f)
    }
}
