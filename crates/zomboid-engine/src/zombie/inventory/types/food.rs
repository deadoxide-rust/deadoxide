//! zombie.inventory.types.Food: age, nutrition, cooking and freezing state as a save stores them.
use crate::java_nio::{
    read_string, write_string, BitHeaderRead, BitHeaderWrite, ByteBuffer, ByteBufferWriter,
    HeaderSize,
};
use crate::zombie::characters::animals::animal_gene::AnimalGene;

/// zombie.inventory.types.Food, the fields its load resets to constants and then reads (so all of them come from the
/// save). The milk fields are not reset.
#[derive(Clone, Debug, PartialEq)]
pub struct FoodSave {
    pub age: f32,
    /// As saved; on a server `-1` becomes the world age after loading.
    pub last_aged: f32,
    pub calories: f32,
    pub proteins: f32,
    pub lipids: f32,
    pub carbohydrates: f32,
    pub hung_change: f32,
    pub base_hunger: f32,
    pub unhappy_change: f32,
    pub boredom_change: f32,
    pub thirst_change: f32,
    pub heat: f32,
    pub last_cook_minute: i32,
    pub cooking_time: f32,
    pub cooked: bool,
    pub burnt: bool,
    pub is_cookable: bool,
    pub dangerous_uncooked: bool,
    pub poison_detection_level: i32,
    pub spices: Option<Vec<String>>,
    pub poison_power: i32,
    pub chef: Option<String>,
    pub off_age: i32,
    pub off_age_max: i32,
    pub pain_reduction: f32,
    pub flu_reduction: i32,
    pub food_sickness_change: i32,
    pub poison: bool,
    pub use_for_poison: i32,
    pub freezing_time: f32,
    pub frozen: bool,
    pub last_frozen_update: f32,
    pub rotten_time: f32,
    pub compost_time: f32,
    pub cooked_in_microwave: bool,
    pub fatigue_change: f32,
    pub end_change: f32,
    /// (milkQty, milkType) where saved.
    pub milk: Option<(i32, String)>,
    pub stress_change: f32,
    /// `isFertilized()`, with what a fertilized egg saves
    pub egg: Option<Box<EggSave>>,
}

/// The fields of a zombie.inventory.types.Food that is a fertilized egg
#[derive(Clone, Debug, PartialEq)]
pub struct EggSave {
    pub time_to_hatch: i32,
    pub fertilized_time: i32,
    /// `animalHatch` and `animalHatchBreed`
    pub animal: String,
    pub breed: String,
    /// `eggGenome`, in the order of the file
    pub genome: Vec<AnimalGene>,
    pub mother_id: i32,
}

impl FoodSave {
    /// zombie.inventory.types.Food.getFoodSicknessChange
    pub fn get_food_sickness_change(&self) -> i32 {
        let v = self.food_sickness_change as f32;
        if self.burnt {
            (v / 3.0f32) as i32
        } else if self.age >= self.off_age as f32 && self.age < self.off_age_max as f32 {
            (v / 1.3f32) as i32
        } else if self.age >= self.off_age_max as f32 {
            (v / 2.2f32) as i32
        } else if self.cooked {
            (v * 1.3f32) as i32
        } else {
            self.food_sickness_change
        }
    }

    /// zombie.inventory.types.Food.multiplyFoodValues
    pub fn multiply_food_values(&mut self, percentage: f32) {
        let part = |v: i32| (v as f32 * percentage) as i32;
        self.boredom_change *= percentage;
        self.unhappy_change *= percentage;
        self.hung_change *= percentage;
        self.flu_reduction = part(self.flu_reduction);
        self.thirst_change *= percentage;
        self.pain_reduction *= percentage;
        self.food_sickness_change = part(self.get_food_sickness_change());
        self.end_change *= percentage;
        self.stress_change *= percentage;
        self.fatigue_change *= percentage;
        self.calories *= percentage;
        self.carbohydrates *= percentage;
        self.proteins *= percentage;
        self.lipids *= percentage;
        self.poison_power = part(self.poison_power);
    }

    /// zombie.inventory.types.Food.consumeHunger
    pub fn consume_hunger(&mut self, real_used_hunger: f32) {
        let used = (real_used_hunger / self.hung_change).abs();
        self.multiply_food_values(1.0f32 - used);
    }

    /// zombie.inventory.types.Food.save (after `super.save`)
    pub fn save(&self, w: &mut ByteBufferWriter) -> Result<(), String> {
        w.put_float(self.age);
        w.put_float(self.last_aged);
        let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        if self.calories != 0.0
            || self.proteins != 0.0
            || self.lipids != 0.0
            || self.carbohydrates != 0.0
        {
            header.add_flags(1);
            w.put_float(self.calories);
            w.put_float(self.proteins);
            w.put_float(self.lipids);
            w.put_float(self.carbohydrates);
        }
        if self.hung_change != 0.0 {
            header.add_flags(2);
            w.put_float(self.hung_change);
        }
        if self.base_hunger != 0.0 {
            header.add_flags(4);
            w.put_float(self.base_hunger);
        }
        if self.unhappy_change != 0.0 {
            header.add_flags(8);
            w.put_float(self.unhappy_change);
        }
        if self.boredom_change != 0.0 {
            header.add_flags(16);
            w.put_float(self.boredom_change);
        }
        if self.thirst_change != 0.0 {
            header.add_flags(32);
            w.put_float(self.thirst_change);
        }
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Integer, w);
        if self.heat != 1.0 {
            bits.add_flags(1);
            w.put_float(self.heat);
        }
        if self.last_cook_minute != 0 {
            bits.add_flags(2);
            w.put_int(self.last_cook_minute);
        }
        if self.cooking_time != 0.0 {
            bits.add_flags(4);
            w.put_float(self.cooking_time);
        }
        if self.cooked {
            bits.add_flags(8);
        }
        if self.burnt {
            bits.add_flags(16);
        }
        if self.is_cookable {
            bits.add_flags(32);
        }
        if self.dangerous_uncooked {
            bits.add_flags(64);
        }
        if self.poison_detection_level != -1 {
            bits.add_flags(128);
            w.put(self.poison_detection_level as i8);
        }
        if let Some(spices) = &self.spices {
            bits.add_flags(256);
            w.put(spices.len() as i8);
            for s in spices {
                write_string(w, Some(s));
            }
        }
        if self.poison_power != 0 {
            bits.add_flags(512);
            w.put(self.poison_power as i8);
        }
        if let Some(c) = &self.chef {
            bits.add_flags(1024);
            write_string(w, Some(c));
        }
        if f64::from(self.off_age) != 1.0e9 {
            bits.add_flags(2048);
            w.put_int(self.off_age);
        }
        if f64::from(self.off_age_max) != 1.0e9 {
            bits.add_flags(4096);
            w.put_int(self.off_age_max);
        }
        if self.pain_reduction != 0.0 {
            bits.add_flags(8192);
            w.put_float(self.pain_reduction);
        }
        if self.flu_reduction != 0 {
            bits.add_flags(16384);
            w.put_int(self.flu_reduction);
        }
        if self.food_sickness_change != 0 {
            bits.add_flags(32768);
            w.put_int(self.food_sickness_change);
        }
        if self.poison {
            bits.add_flags(65536);
        }
        if self.use_for_poison != 0 {
            bits.add_flags(131072);
            w.put_short(self.use_for_poison as i16);
        }
        if self.freezing_time != 0.0 {
            bits.add_flags(262144);
            w.put_float(self.freezing_time);
        }
        if self.frozen {
            bits.add_flags(524288);
        }
        if self.last_frozen_update != 0.0 {
            bits.add_flags(1048576);
            w.put_float(self.last_frozen_update);
        }
        if self.rotten_time != 0.0 {
            bits.add_flags(2097152);
            w.put_float(self.rotten_time);
        }
        if self.compost_time != 0.0 {
            bits.add_flags(4194304);
            w.put_float(self.compost_time);
        }
        if self.cooked_in_microwave {
            bits.add_flags(8388608);
        }
        if self.fatigue_change != 0.0 {
            bits.add_flags(16777216);
            w.put_float(self.fatigue_change);
        }
        if self.end_change != 0.0 {
            bits.add_flags(33554432);
            w.put_float(self.end_change);
        }
        if let Some((qty, milk_type)) = self.milk.as_ref().filter(|m| m.0 > 0) {
            bits.add_flags(67108864);
            w.put_int(*qty);
            write_string(w, Some(milk_type));
        }
        if let Some(egg) = &self.egg {
            bits.add_flags(134217728);
            w.put_int(egg.time_to_hatch);
            w.put_int(egg.fertilized_time);
            write_string(w, Some(&egg.animal));
            write_string(w, Some(&egg.breed));
            w.put_int(egg.genome.len() as i32);
            for gene in &egg.genome {
                gene.save(w);
            }
            w.put_int(egg.mother_id);
        }
        if self.stress_change != 0.0 {
            bits.add_flags(268435456);
            w.put_float(self.stress_change);
        }
        if !bits.equals(0) {
            header.add_flags(64);
            bits.write(w)?;
        } else {
            w.set_position(bits.start_position())?;
        }
        header.write(w)
    }

    /// zombie.inventory.types.Food.load after `super.load`.
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut f = FoodSave {
            age: 0.0,
            last_aged: 0.0,
            calories: 0.0,
            proteins: 0.0,
            lipids: 0.0,
            carbohydrates: 0.0,
            hung_change: 0.0,
            base_hunger: 0.0,
            unhappy_change: 0.0,
            boredom_change: 0.0,
            thirst_change: 0.0,
            heat: 1.0,
            last_cook_minute: 0,
            cooking_time: 0.0,
            cooked: false,
            burnt: false,
            is_cookable: false,
            dangerous_uncooked: false,
            poison_detection_level: -1,
            spices: None,
            poison_power: 0,
            chef: None,
            off_age: 1_000_000_000,
            off_age_max: 1_000_000_000,
            pain_reduction: 0.0,
            flu_reduction: 0,
            food_sickness_change: 0,
            poison: false,
            use_for_poison: 0,
            freezing_time: 0.0,
            frozen: false,
            last_frozen_update: 0.0,
            rotten_time: 0.0,
            compost_time: 0.0,
            cooked_in_microwave: false,
            fatigue_change: 0.0,
            end_change: 0.0,
            milk: None,
            stress_change: 0.0,
            egg: None,
        };
        f.age = b.get_float()?;
        f.last_aged = b.get_float()?;
        let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !header.equals(0) {
            if header.has_flags(1)? {
                f.calories = b.get_float()?;
                f.proteins = b.get_float()?;
                f.lipids = b.get_float()?;
                f.carbohydrates = b.get_float()?;
            }
            if header.has_flags(2)? {
                f.hung_change = b.get_float()?;
            }
            if header.has_flags(4)? {
                f.base_hunger = b.get_float()?;
            }
            if header.has_flags(8)? {
                f.unhappy_change = b.get_float()?;
            }
            if header.has_flags(16)? {
                f.boredom_change = b.get_float()?;
            }
            if header.has_flags(32)? {
                f.thirst_change = b.get_float()?;
            }
            if header.has_flags(64)? {
                let bits = BitHeaderRead::alloc_read(HeaderSize::Integer, b)?;
                if bits.has_flags(1)? {
                    f.heat = b.get_float()?;
                }
                if bits.has_flags(2)? {
                    f.last_cook_minute = b.get_int()?;
                }
                if bits.has_flags(4)? {
                    f.cooking_time = b.get_float()?;
                }
                f.cooked = bits.has_flags(8)?;
                f.burnt = bits.has_flags(16)?;
                f.is_cookable = bits.has_flags(32)?;
                f.dangerous_uncooked = bits.has_flags(64)?;
                if bits.has_flags(128)? {
                    f.poison_detection_level = i32::from(b.get()?);
                }
                if bits.has_flags(256)? {
                    let size = i32::from(b.get()?);
                    let mut spices = Vec::new();
                    for _ in 0..size.max(0) {
                        spices.push(read_string(b)?);
                    }
                    f.spices = Some(spices);
                }
                if bits.has_flags(512)? {
                    f.poison_power = i32::from(b.get()?);
                }
                if bits.has_flags(1024)? {
                    f.chef = Some(read_string(b)?);
                }
                if bits.has_flags(2048)? {
                    f.off_age = b.get_int()?;
                }
                if bits.has_flags(4096)? {
                    f.off_age_max = b.get_int()?;
                }
                if bits.has_flags(8192)? {
                    f.pain_reduction = b.get_float()?;
                }
                if bits.has_flags(16384)? {
                    f.flu_reduction = b.get_int()?;
                }
                if bits.has_flags(32768)? {
                    f.food_sickness_change = b.get_int()?;
                }
                f.poison = bits.has_flags(65536)?;
                if bits.has_flags(131072)? {
                    f.use_for_poison = i32::from(b.get_short()?);
                }
                if bits.has_flags(262144)? {
                    f.freezing_time = b.get_float()?;
                }
                f.frozen = bits.has_flags(524288)?;
                if bits.has_flags(1048576)? {
                    f.last_frozen_update = b.get_float()?;
                }
                if bits.has_flags(2097152)? {
                    f.rotten_time = b.get_float()?;
                }
                if bits.has_flags(4194304)? {
                    f.compost_time = b.get_float()?;
                }
                f.cooked_in_microwave = bits.has_flags(8388608)?;
                if bits.has_flags(16777216)? {
                    f.fatigue_change = b.get_float()?;
                }
                if bits.has_flags(33554432)? {
                    f.end_change = b.get_float()?;
                }
                if bits.has_flags(67108864)? {
                    let qty = b.get_int()?;
                    f.milk = Some((qty, read_string(b)?));
                }
                if bits.has_flags(134217728)? {
                    let (time_to_hatch, fertilized_time) = (b.get_int()?, b.get_int()?);
                    let (animal, breed) = (read_string(b)?, read_string(b)?);
                    let mut genome = Vec::new();
                    // not made here: the id `new AnimalGene()` draws, which the load writes over
                    for _ in 0..b.get_int()? {
                        genome.push(AnimalGene::load(b)?);
                    }
                    f.egg = Some(Box::new(EggSave {
                        time_to_hatch,
                        fertilized_time,
                        animal,
                        breed,
                        genome,
                        mother_id: b.get_int()?,
                    }));
                }
                if bits.has_flags(268435456)? {
                    f.stress_change = b.get_float()?;
                }
            }
        }
        Ok(f)
    }
}
