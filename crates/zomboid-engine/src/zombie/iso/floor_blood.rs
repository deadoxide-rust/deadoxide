//! The blood on the ground: zombie.iso.IsoChunk.addBloodSplat, zombie.iso.IsoFloorBloodSplat and what
//! FBORenderCell.renderOneLevel_Blood makes of it.
//!
//! NOT PORTED: `floorBloodSplatsFade` (the oldest of more than 1000 splats of a chunk goes at once, not over five seconds).
use super::chunk_save::{ChunkSave, FloorBloodSplat};
use super::iso_chunk::IsoChunk;
use super::sprite_details::iso_flag_type::IsoFlagType;
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.iso.IsoFloorBloodSplat.FLOOR_BLOOD_TYPES
pub const FLOOR_BLOOD_TYPES: [&str; 21] = [
    "blood_floor_small_01",
    "blood_floor_small_02",
    "blood_floor_small_03",
    "blood_floor_small_04",
    "blood_floor_small_05",
    "blood_floor_small_06",
    "blood_floor_small_07",
    "blood_floor_small_08",
    "blood_floor_med_01",
    "blood_floor_med_02",
    "blood_floor_med_03",
    "blood_floor_med_04",
    "blood_floor_med_05",
    "blood_floor_med_06",
    "blood_floor_med_07",
    "blood_floor_med_08",
    "blood_floor_large_01",
    "blood_floor_large_02",
    "blood_floor_large_03",
    "blood_floor_large_04",
    "blood_floor_large_05",
];

/// zombie.iso.IsoChunk.renderByIndex: which of ten splats the option BloodDecals (1..=10) draws
const RENDER_BY_INDEX: [[u8; 10]; 10] = [
    [1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 0, 0, 0, 0, 1, 0, 0, 0, 0],
    [1, 0, 0, 1, 0, 0, 1, 0, 0, 0],
    [1, 0, 0, 1, 0, 1, 0, 0, 1, 0],
    [1, 0, 1, 0, 1, 0, 1, 0, 1, 0],
    [1, 1, 0, 1, 1, 0, 1, 1, 0, 0],
    [1, 1, 0, 1, 1, 0, 1, 1, 0, 1],
    [1, 1, 1, 1, 0, 1, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 1, 1, 0],
    [1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
];

/// `new BoundedQueue<>(1000)`
const MOST: usize = 1000;

/// One call of `chunk.addBloodSplat(x, y, z, type)`, in world squares, before the chunk took it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spill {
    pub at: [f32; 3],
    pub kind: i32,
}

impl Spill {
    pub fn chunk(&self) -> (i32, i32) {
        (
            fastfloor(self.at[0]).div_euclid(8),
            fastfloor(self.at[1]).div_euclid(8),
        )
    }
}

/// A bit of flesh thrown at `at` with that velocity, the constructor's draws included (`IsoZombieGiblets`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Giblet {
    pub at: [f32; 3],
    pub velocity: [f32; 2],
}

impl Giblet {
    /// The `IsoZombieGiblets` constructor: both velocities get `Rand.Next(4000) / 10000.0F - 0.2F`, then the sprite is
    /// hidden when `Rand.Next(3) != 0`.
    pub fn new<R: JavaRandom>(
        rand: &mut RandAbstract<R>,
        at: [f32; 3],
        velocity: [f32; 2],
    ) -> Self {
        let x = rand.next(4000) as f32 / 10000.0 - 0.2;
        let y = rand.next(4000) as f32 / 10000.0 - 0.2;
        rand.next(3);
        Giblet {
            at,
            velocity: [velocity[0] + x, velocity[1] + y],
        }
    }

    /// zombie.iso.objects.IsoZombieGiblets.update and zombie.iso.IsoPhysicsObject.update until it lies still, at 30
    /// frames a second and all at once: the blood it drips on its way. NOT PORTED: the walls that stop it, a fall to a
    /// lower floor, and its picture.
    pub fn fall<R: JavaRandom>(self, rand: &mut RandAbstract<R>, spills: &mut Vec<Spill>) {
        let [mut x, mut y, mut z] = self.at;
        let [mut vx, mut vy] = self.velocity;
        let floor = fastfloor(z) as f32;
        let mut vz = 0.0f32;
        // the velocities lose a tenth each frame: under 0.0001 long before
        for _ in 0..300 {
            if rand.next(12) == 0 && z > floor {
                let kind = rand.next(8);
                spills.push(Spill {
                    at: [x, y, floor],
                    kind,
                });
            }
            let (px, py) = (vx, vy);
            let decay = 1.0f32 - 0.1;
            vx *= decay;
            vy *= decay;
            vz = (vz - 0.005).max(-0.05);
            x += (px - vx) * 3.0 * decay;
            y += (py - vy) * 3.0 * decay;
            z += vz * 0.4;
            if z < floor {
                z = floor;
                vz = -vz * 0.5;
            }
            if vx.abs() < 1.0e-4 {
                vx = 0.0;
            }
            if vy.abs() < 1.0e-4 {
                vy = 0.0;
            }
            if vx == 0.0 && vy == 0.0 && z == floor {
                break;
            }
        }
    }
}

impl IsoChunk {
    /// zombie.iso.IsoGridSquare.removeBlood(false, onlyWall)
    pub fn remove_blood(&mut self, at: (i32, i32, i32), only_wall: bool) {
        let (x, y, z) = at;
        if let Some(sq) = self.get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z) {
            for o in &mut sq.objects {
                if let Some(save) = &mut o.save {
                    save.wall_blood_splats.clear();
                }
            }
        }
        if !only_wall {
            self.remove_floor_blood((x, y));
        }
    }

    /// zombie.iso.IsoChunk.addBloodSplat; false: nothing changed
    pub fn add_blood_splat(&mut self, spill: &Spill, world_age: f32) -> bool {
        let [x, y, z] = spill.at;
        let (cx, cy) = ((self.wx * 8) as f32, (self.wy * 8) as f32);
        if x < cx || x >= ((self.wx + 1) * 8) as f32 || y < cy || y >= ((self.wy + 1) * 8) as f32 {
            return false;
        }
        let solid = self
            .get_grid_square(fastfloor(x - cx), fastfloor(y - cy), fastfloor(z))
            .is_some_and(|sq| sq.has(IsoFlagType::solidfloor));
        if !solid {
            return false;
        }
        let save = self.save.get_or_insert_with(Box::default);
        let index = if spill.kind < 8 {
            next_splat_index(save) + 1
        } else {
            0
        };
        if save.floor_blood_splats.len() >= MOST {
            save.floor_blood_splats.remove(0);
        }
        save.floor_blood_splats.push(FloorBloodSplat {
            x: x - cx,
            y: y - cy,
            z,
            r#type: spill.kind,
            world_age,
            index,
        });
        true
    }

    /// The blood of `IsoChunk.load`: `GameTime.minHours` of its age, and the sandbox's BloodSplatLifespanDays.
    pub fn age_blood(&mut self, lifespan_days: i32, world_age: f32) {
        let Some(save) = self.save.as_deref_mut() else {
            return;
        };
        save.floor_blood_splats.retain_mut(|s| {
            s.world_age = s.world_age.min(world_age);
            lifespan_days <= 0 || world_age - s.world_age < (lifespan_days * 24) as f32
        });
    }

    /// zombie.iso.IsoGridSquare.haveBloodFloor of the square
    pub fn have_floor_blood(&self, (x, y): (i32, i32)) -> bool {
        self.blood().iter().any(|s| {
            let (sx, sy) = (s.x + (self.wx * 8) as f32, s.y + (self.wy * 8) as f32);
            let near = |v: f32, at: i32| v as i32 >= at - 1 && v as i32 <= at + 1;
            near(sx, x) && near(sy, y)
        })
    }

    /// The part of zombie.iso.IsoGridSquare.removeBlood about the ground: the splats up to a square away, of this chunk
    /// alone and of every level, as in the original.
    pub fn remove_floor_blood(&mut self, (x, y): (i32, i32)) -> bool {
        let (cx, cy) = ((self.wx * 8) as f32, (self.wy * 8) as f32);
        let Some(save) = self.save.as_deref_mut() else {
            return false;
        };
        let before = save.floor_blood_splats.len();
        save.floor_blood_splats.retain(|s| {
            let (sx, sy) = ((cx + s.x) as i32, (cy + s.y) as i32);
            !(sx >= x - 1 && sx <= x + 1 && sy >= y - 1 && sy <= y + 1)
        });
        save.floor_blood_splats.len() != before
    }

    /// zombie.iso.IsoChunk.floorBloodSplats
    pub fn blood(&self) -> &[FloorBloodSplat] {
        self.save.as_deref().map_or(&[], |s| &s.floor_blood_splats)
    }
}

/// zombie.iso.IsoChunk.nextSplatIndex, which goes from 1 to 10 and starts again: `s.index % 10` of the last small splat.
fn next_splat_index(save: &ChunkSave) -> i32 {
    let last = save.floor_blood_splats.iter().rev().find(|s| s.r#type < 8);
    last.map_or(0, |s| s.index.rem_euclid(10))
}

/// The splats of one level of a chunk that renderOneLevel_Blood draws, sorted by type; `area`: minX, minY, maxX, maxY in
/// world squares. `option` is Core.getOptionBloodDecals.
pub fn drawn(chunk: &IsoChunk, level: i32, area: [i32; 4], option: i32) -> Vec<&FloorBloodSplat> {
    let Some(shown) = usize::try_from(option - 1)
        .ok()
        .and_then(|i| RENDER_BY_INDEX.get(i))
    else {
        return Vec::new();
    };
    let (cx, cy) = ((chunk.wx * 8) as f32, (chunk.wy * 8) as f32);
    let [min_x, min_y, max_x, max_y] = area.map(|v| v as f32);
    let mut out: Vec<_> = chunk
        .blood()
        .iter()
        .filter(|b| {
            ((b.index < 1 || b.index > 10) || shown[(b.index - 1) as usize] != 0)
                && cx + b.x >= min_x
                && cx + b.x <= max_x
                && cy + b.y >= min_y
                && cy + b.y <= max_y
                && fastfloor(b.z) == level
                && (0..FLOOR_BLOOD_TYPES.len() as i32).contains(&b.r#type)
        })
        .collect();
    out.sort_by_key(|b| b.r#type);
    out
}

/// The colour renderOneLevel_Blood gives a splat, before the light of its square.
pub fn colour(b: &FloorBloodSplat, world_age: f32) -> [f32; 4] {
    let kind = (b.r#type + 1) as f32;
    let mut aa = (b.x + b.y / b.x) * kind;
    let mut bb = aa * b.x / b.y * kind / (aa + b.y);
    let mut cc = bb * aa * bb * b.x / (b.y + 2.0);
    aa *= 42367.543;
    bb *= 6367.123;
    cc *= 23367.133;
    aa = aa % 1000.0 / 1000.0;
    bb = bb % 1000.0 / 1000.0;
    cc = cc % 1000.0 / 1000.0;
    if aa > 0.25 {
        aa = 0.25;
    }
    let mut c = [1.0 - aa * 2.0, 1.0 - aa * 2.0, 1.0 - aa * 2.0, 0.27];
    c[0] += bb / 3.0;
    c[1] -= cc / 3.0;
    c[2] -= cc / 3.0;
    let age = world_age - b.world_age;
    let (shade, alpha) = if (0.0..72.0).contains(&age) {
        let f = 1.0 - age / 72.0;
        (0.2 + f * 0.8, 0.25 + f * 0.75)
    } else {
        (0.2, 0.25)
    };
    for v in &mut c[..3] {
        *v *= shade;
    }
    c[3] *= alpha;
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn splat(x: f32, kind: i32, index: i32) -> FloorBloodSplat {
        FloorBloodSplat {
            x,
            y: 1.5,
            z: 0.0,
            r#type: kind,
            world_age: 10.0,
            index,
        }
    }

    fn with(splats: Vec<FloorBloodSplat>) -> IsoChunk {
        let mut c = IsoChunk::new(1, 0);
        c.save.get_or_insert_with(Box::default).floor_blood_splats = splats;
        c
    }

    #[test]
    fn the_index_goes_round_and_large_splats_have_none() {
        let next = |s| next_splat_index(with(s).save.as_ref().unwrap());
        assert_eq!(next(vec![]), 0);
        assert_eq!(next(vec![splat(1.0, 3, 10)]), 0);
        assert_eq!(next(vec![splat(1.0, 3, 4), splat(1.0, 12, 0)]), 4);
    }

    #[test]
    fn the_option_and_the_area_choose() {
        let c = with(vec![splat(1.0, 9, 0), splat(1.0, 3, 2), splat(7.0, 2, 1)]);
        let kinds = |area, option| -> Vec<i32> {
            drawn(&c, 0, area, option)
                .iter()
                .map(|b| b.r#type)
                .collect()
        };
        assert_eq!(kinds([8, 0, 16, 8], 10), [2, 3, 9]);
        assert_eq!(kinds([8, 0, 16, 8], 1), [2, 9]);
        assert_eq!(kinds([8, 0, 16, 8], 0), [0i32; 0]);
        assert_eq!(kinds([-1, -1, 9, 9], 10), [3, 9]);
    }

    #[test]
    fn old_blood_goes_and_dries() {
        let mut c = with(vec![splat(1.0, 1, 1)]);
        let (fresh, dry) = (
            colour(&c.blood()[0].clone(), 10.0),
            colour(&c.blood()[0].clone(), 90.0),
        );
        assert!((dry[3] - 0.27 * 0.25).abs() < 1e-6 && fresh[3] > dry[3] && fresh[0] > dry[0]);
        c.age_blood(0, 1000.0);
        assert_eq!(c.blood().len(), 1);
        c.age_blood(1, 34.0);
        assert!(c.blood().is_empty());
    }
}
