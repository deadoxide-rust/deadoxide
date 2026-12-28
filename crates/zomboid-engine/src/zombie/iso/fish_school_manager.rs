//! zombie.iso.FishSchoolManager: where the fish are, the chum thrown in the water and the noise that scares them, with
//! the save's `fishingData.bin`. What the original reads from other singletons comes in `FishingWorld`.
//! NOT PORTED: the debug circles and the network's setFishingData / receiveFishingData.
use super::fish_splash::Water;
use super::iso_meta_grid::{IsoMetaGrid, ZoneRef};
use crate::gnu::trove::TLongHashMap;
use crate::java;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::zombie::core::math::pz_math;

/// zombie.iso.FishSchoolManager.ChumData
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChumData {
    pub max_force_time: i32,
    pub end_time: i32,
}

/// The rest of the game as the fish see it.
pub struct FishingWorld<'a> {
    pub meta_grid: &'a mut IsoMetaGrid,
    /// getCurrentGameTimeInMinutes: `GameTime.instance.getCalender().getTimeInMillis() / 60000`
    pub minutes: i32,
    /// SandboxOptions.instance.fishAbundance
    pub fish_abundance: i32,
    /// The Lua table `Fishing.NoFishZones` (x1, y1, x2, y2 of the entries 0 to size - 1), read when the manager's list
    /// is empty; None for a nil table
    pub no_fish_zones: Option<&'a [[i32; 4]]>,
}

/// zombie.iso.FishSchoolManager, its static maps included.
#[derive(Clone, Debug)]
pub struct FishSchoolManager {
    noise_fish_point_disabler: TLongHashMap<i32>,
    /// ZoneData: the fishing zone of a point, or null
    zone_cache: TLongHashMap<Option<ZoneRef>>,
    pub chum_points: TLongHashMap<ChumData>,
    pub seed: i32,
    pub trash_seed: i32,
    no_fish_zones: Vec<[i32; 4]>,
}

impl Default for FishSchoolManager {
    fn default() -> Self {
        FishSchoolManager {
            noise_fish_point_disabler: TLongHashMap::default(),
            zone_cache: TLongHashMap::default(),
            chum_points: TLongHashMap::default(),
            seed: -1,
            trash_seed: -1,
            no_fish_zones: Vec::new(),
        }
    }
}

/// coordsToHash
fn coords_to_hash(x: i32, y: i32) -> i64 {
    let (lx, ly) = (i64::from(x), i64::from(y));
    let x1 = if x >= 0 { 2 * lx } else { -2 * lx - 1 };
    let y1 = if y >= 0 { 2 * ly } else { -2 * ly - 1 };
    let sum = if x1 >= y1 {
        x1.wrapping_mul(x1).wrapping_add(x1).wrapping_add(y1)
    } else {
        x1.wrapping_add(y1.wrapping_mul(y1))
    };
    let c = sum / 2;
    if (x >= 0 || y >= 0) && (x < 0 || y < 0) {
        -c - 1
    } else {
        c
    }
}

/// procedureRandomFloat (javap: a double division by 536870912.0, which Vineflower prints as `5.368709E8F`)
fn procedure_random_float(x: i32, y: i32, seed: i32) -> f32 {
    let spread = |v: i32| {
        let v = i64::from(v);
        (v << 13) ^ v
    };
    let (x, y, seed) = (spread(x), spread(y), spread(seed));
    let product = |v: &[i64]| v.iter().fold(1i64, |a, b| a.wrapping_mul(*b));
    let t = [
        product(&[x, 790169]),
        product(&[x, x, x, 15731]),
        product(&[y, 789221]),
        product(&[y, y, y, 16057]),
        product(&[seed, 788317]),
        product(&[seed, seed, seed, 15401]),
        product(&[x, y, 209123]),
        product(&[y, seed, 209581]),
        product(&[x, seed, 208501]),
        product(&[x, y, seed, 15749]),
        1376312588,
    ]
    .iter()
    .fold(0i64, |a, b| a.wrapping_add(*b));
    (((t % 1073741824) as f64 / 536870912.0 + 2.0) / 4.0) as f32
}

/// dist
fn dist(x1: i32, y1: i32, x2: i32, y2: i32) -> f64 {
    let dx = x2 as f32 - x1 as f32;
    let dy = y2 as f32 - y1 as f32;
    f64::from(dx * dx + dy * dy).sqrt()
}

impl FishSchoolManager {
    /// generateSeed; `rand` is Rand.Next(int).
    pub fn generate_seed(&mut self, rand: &mut dyn FnMut(i32) -> i32) {
        if self.seed == -1 {
            self.seed = rand(100000);
        }
        if self.trash_seed == -1 {
            self.trash_seed = rand(100000);
        }
    }

    /// updateSeed
    pub fn update_seed(&mut self, rand: &mut dyn FnMut(i32) -> i32) {
        self.noise_fish_point_disabler.clear();
        self.zone_cache.clear();
        self.seed = rand(100000);
    }

    /// init in single player with the bytes of `fishingData.bin` (None: no file). The seed of the world left before
    /// stays when the save has none, as in the original. The error is the one the original logs and goes on.
    pub fn init(
        &mut self,
        data: Option<&[u8]>,
        rand: &mut dyn FnMut(i32) -> i32,
    ) -> Result<(), String> {
        self.noise_fish_point_disabler.clear();
        self.zone_cache.clear();
        self.chum_points.clear();
        self.trash_seed = -1;
        self.no_fish_zones.clear();
        let r = data.map_or(Ok(()), |d| self.load(d));
        self.generate_seed(rand);
        r
    }

    /// load: what was read before an error stays.
    pub fn load(&mut self, data: &[u8]) -> Result<(), String> {
        let mut bb = ByteBuffer::wrap_slice_buffer(data);
        self.seed = bb.get_int()?;
        self.trash_seed = bb.get_int()?;
        for _ in 0..bb.get_int()? {
            let key = bb.get_long()?;
            let max_force_time = bb.get_int()?;
            let end_time = bb.get_int()?;
            let chum = ChumData {
                max_force_time,
                end_time,
            };
            self.chum_points.put(key, chum);
        }
        Ok(())
    }

    /// save: the bytes of `fishingData.bin`.
    pub fn save(&self) -> Vec<u8> {
        let mut w = ByteBufferWriter::new();
        w.put_int(self.seed);
        w.put_int(self.trash_seed);
        w.put_int(self.chum_points.len() as i32);
        for (key, chum) in self.chum_points.iter() {
            w.put_long(key);
            w.put_int(chum.max_force_time);
            w.put_int(chum.end_time);
        }
        w.bytes().to_vec()
    }

    /// The world the zones of `zoneCache` belong to is gone. The original keeps them until the next `updateSeed`.
    pub fn forget_zones(&mut self) {
        self.zone_cache = TLongHashMap::default();
    }

    /// updateFishingData
    pub fn update_fishing_data(&mut self, w: &mut FishingWorld) {
        let now = w.minutes;
        self.noise_fish_point_disabler.retain(|_, v| now <= *v);
        self.chum_points.retain(|_, v| now <= v.end_time);
        for zone in self.zone_cache.iter().filter_map(|(_, z)| *z) {
            let zone = &mut w.meta_grid.zones[zone.0 as usize];
            if now > zone.last_action_timestamp.wrapping_add(7200) {
                zone.name = Some("0".to_string());
                zone.last_action_timestamp = now;
            }
        }
    }

    /// isNoFishZone(x, y)
    fn is_no_fish_zone(&mut self, x: i32, y: i32, w: &FishingWorld) -> bool {
        if self.no_fish_zones.is_empty() {
            match w.no_fish_zones {
                Some(zones) => self.no_fish_zones.extend_from_slice(zones),
                None => return true,
            }
        }
        let mut zones = self.no_fish_zones.iter();
        zones.any(|z| x >= z[0] && x <= z[2] && y >= z[1] && y <= z[3])
    }

    /// isFishPoint(x, y)
    pub fn is_fish_point(&mut self, x: i32, y: i32, w: &FishingWorld) -> bool {
        !self.is_no_fish_zone(x, y, w) && procedure_random_float(x, y, self.seed) > 0.995
    }

    /// getFishPointRadius
    fn get_fish_point_radius(&self, x: i32, y: i32) -> f32 {
        procedure_random_float(x, y, self.seed.wrapping_add(6599))
    }

    /// isTrashPoint
    fn is_trash_point(&self, x: i32, y: i32) -> bool {
        procedure_random_float(x, y, self.trash_seed.wrapping_add(9281)) > 0.99
    }

    /// getTrashPointRadius
    fn get_trash_point_radius(&self, x: i32, y: i32) -> f32 {
        procedure_random_float(x, y, self.trash_seed.wrapping_add(8573))
    }

    /// The first "Fishing" zone of a square
    fn fishing_zone(x: i32, y: i32, w: &mut FishingWorld) -> Option<ZoneRef> {
        let zones = w.meta_grid.get_zones_at(x, y, 0);
        let fishing = |z: &ZoneRef| {
            let zone = &w.meta_grid.zones[z.0 as usize];
            zone.type_.as_deref() == Some("Fishing")
        };
        zones.into_iter().find(fishing)
    }

    /// getNumberOfFishInPoint
    pub fn get_number_of_fish_in_point(&mut self, x: i32, y: i32, w: &mut FishingWorld) -> i32 {
        let share = procedure_random_float(x, y, self.seed.wrapping_add(7297)) * 40.0f32;
        let default_number = (f64::from(share) * (f64::from(w.fish_abundance) / 5.0)) as i32;
        let key = coords_to_hash(x, y);
        let zone = match self.zone_cache.get(key) {
            Some(zone) => *zone,
            None => {
                let zone = Self::fishing_zone(x, y, w);
                self.zone_cache.put(key, zone);
                zone
            }
        };
        // ZoneData.getCatchedFishNum
        let caught = zone.map_or(0, |z| {
            pz_math::try_parse_int(w.meta_grid.zones[z.0 as usize].name.as_deref(), 0)
        });
        default_number.wrapping_sub(caught)
    }

    /// Whether the number of a square makes it a shoal's, which only the seed changes (isFishPoint without its zones)
    pub fn is_shoal(&self, x: i32, y: i32) -> bool {
        procedure_random_float(x, y, self.seed) > 0.995
    }

    /// The water squares of a chunk in generateSplashes: where it calls generateSplashInRadius, and with what
    /// radiusCoeff. `rand` is Rand.Next(int).
    pub fn generate_splashes(
        &mut self,
        water: &Water,
        w: &mut FishingWorld,
        rand: &mut dyn FnMut(i32) -> i32,
    ) -> Vec<((i32, i32), f32)> {
        let mut out = Vec::new();
        // without chum only the shoals draw
        let squares = if self.chum_points.is_empty() {
            &water.shoals
        } else {
            &water.squares
        };
        for &(x, y) in squares {
            let key = coords_to_hash(x, y);
            if self.noise_fish_point_disabler.contains_key(key) {
                continue;
            }
            // initNearbyNoFishZones leaves out only the zones no loaded square is in
            let mut zones = self.no_fish_zones.iter();
            let none = zones.any(|z| x >= z[0] && x <= z[2] && y >= z[1] && y <= z[3]);
            if !none && self.is_shoal(x, y) {
                let fish = self.get_number_of_fish_in_point(x, y, w);
                if fish > 0 && rand((12 + (30 - fish) * 2).max(1)) == 0 {
                    out.push(((x, y), self.get_fish_point_radius(x, y)));
                }
            }
            if let Some(chum) = self.chum_points.get(key) {
                let left = chum.max_force_time.wrapping_sub(w.minutes);
                if rand(left.max(5) * 2 + 60) == 0 {
                    out.push(((x, y), 0.3));
                }
            }
        }
        out
    }

    /// addSoundNoise
    pub fn add_sound_noise(&mut self, x: i32, y: i32, radius: i32, w: &FishingWorld) {
        for i in x - radius..=x + radius {
            for j in y - radius..=y + radius {
                let key = coords_to_hash(i, j);
                if dist(x, y, i, j) <= f64::from(radius)
                    && (self.is_fish_point(i, j, w) || self.chum_points.contains_key(key))
                {
                    let until = w.minutes.wrapping_add(180);
                    self.noise_fish_point_disabler.put(key, until);
                }
            }
        }
    }

    /// addChum
    pub fn add_chum(&mut self, x: i32, y: i32, force: i32, minutes: i32) {
        let max_force_time = minutes.wrapping_add(100);
        let chum = ChumData {
            max_force_time,
            end_time: max_force_time.wrapping_add(force),
        };
        self.chum_points.put(coords_to_hash(x, y), chum);
    }

    /// catchFish; the error is Integer.parseInt's for a zone whose name is no number.
    pub fn catch_fish(&mut self, x: i32, y: i32, w: &mut FishingWorld) -> Result<(), String> {
        let zone = self.get_or_create_fishing_zone(x, y, w)?;
        let z = &mut w.meta_grid.zones[zone.0 as usize];
        let name = z.name.as_deref().unwrap_or_default();
        let number = java::parse_int(name).ok_or_else(|| {
            format!("java.lang.NumberFormatException: For input string: \"{name}\"")
        })?;
        z.name = Some(number.wrapping_add(1).to_string());
        z.original_name = z.name.clone();
        z.last_action_timestamp = w.minutes;
        for i in x - 20..=x + 20 {
            for j in y - 20..=y + 20 {
                if self.is_fish_point(i, j, w) {
                    self.zone_cache.put(coords_to_hash(i, j), Some(zone));
                }
            }
        }
        Ok(())
    }

    /// getOrCreateFishingZone
    fn get_or_create_fishing_zone(
        &self,
        x: i32,
        y: i32,
        w: &mut FishingWorld,
    ) -> Result<ZoneRef, String> {
        if let Some(zone) = Self::fishing_zone(x, y, w) {
            return Ok(zone);
        }
        let made = w.meta_grid.zones.len();
        let (type_, mut log) = (Some("Fishing"), Vec::new());
        w.meta_grid
            .register_new_zone(Some("0"), type_, x - 20, y - 20, 0, 40, 40, &mut log);
        // off the map's edge the original goes on with a zone that is in no list
        if w.meta_grid.zones.len() == made {
            return Err(format!("not ported: {}", log.concat()));
        }
        w.meta_grid.zones[made].last_action_timestamp = w.minutes;
        Ok(ZoneRef(made as u32))
    }

    /// getFishAbundance
    pub fn get_fish_abundance(&mut self, x: i32, y: i32, w: &mut FishingWorld) -> f64 {
        let mut result = 0i32;
        for i in -6..=6 {
            for j in -6..=6 {
                let (px, py) = (x.wrapping_add(i), y.wrapping_add(j));
                let key = coords_to_hash(px, py);
                let quiet = !self.noise_fish_point_disabler.contains_key(key);
                if self.is_fish_point(px, py, w) && quiet {
                    let d = dist(x, y, px, py);
                    let r = f64::from(self.get_fish_point_radius(px, py) + 2.0f32);
                    if d <= r {
                        result = result.wrapping_add(self.get_number_of_fish_in_point(px, py, w));
                    } else if d <= r + 1.5 {
                        let n = f64::from(self.get_number_of_fish_in_point(px, py, w));
                        result = (f64::from(result) + n * 0.5) as i32;
                    }
                }
                let Some(chum) = self.chum_points.get(key).copied().filter(|_| quiet) else {
                    continue;
                };
                let d = dist(x, y, px, py);
                let force = match d {
                    d if d <= 3.0 => 15i32,
                    d if d <= 4.5 => 7,
                    _ => continue,
                };
                let left = chum.max_force_time.wrapping_sub(w.minutes);
                result = result.wrapping_add(if w.minutes > chum.max_force_time {
                    force
                } else {
                    force.wrapping_mul(100i32.wrapping_sub(left)) / 100
                });
            }
        }
        f64::from(result.max(0))
    }

    /// getTrashAbundance
    pub fn get_trash_abundance(&self, x: i32, y: i32) -> f64 {
        for i in -6..=6 {
            for j in -6..=6 {
                let (px, py) = (x.wrapping_add(i), y.wrapping_add(j));
                if self.is_trash_point(px, py)
                    && dist(x, y, px, py)
                        < f64::from(4.0f32 * self.get_trash_point_radius(px, py) + 2.0f32)
                {
                    let seed = self.trash_seed.wrapping_add(9601);
                    return f64::from(procedure_random_float(px, py, seed)) / 2.0 + 0.05;
                }
            }
        }
        0.05
    }
}
