//! zombie.iso.objects.IsoFire: the state a chunk save holds, its constructors, what it burns and the stages of its
//! life. The world side (the fire stack, the spread to other squares, the burnt tiles) is `zombie/lua/fire.rs`.

use super::iso_grid_square::IsoGridSquare;
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::java::JavaRandom;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};

/// An IsoSpriteInstance of `attachedAnimSprite`: `AttachAnim(name, "0" + kind, 30, ...)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireAnim {
    pub fire: bool,
    pub kind: u8,
    pub frame: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IsoFire {
    pub life: i32,
    pub spread_delay: i32,
    pub life_stage: i32,
    pub life_stage_timer: i32,
    pub life_stage_duration: i32,
    pub energy: i32,
    pub num_flame_particles: i32,
    pub spread_timer: i32,
    pub age: i32,
    pub perm: bool,
    pub light_radius: i32,
    pub smoke: bool,
    /// The calendar's millis of the save that was loaded, -1 once it was caught up.
    pub saved_update_time: i64,
    pub accum: f32,
    pub anims: Vec<FireAnim>,
    /// `lightSource.getRadius()`, None while there is no light source.
    pub light: Option<i32>,
}

/// What `updateFromTimer` asks of the world, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireStep {
    Burn,
    Spread,
    Extinct,
}

fn anim(fire: bool, kind: u8, rand: &mut dyn JavaRandom) -> FireAnim {
    // AttachAnim(..., randomFrame = true): the instance starts at a frame of the 30
    FireAnim {
        fire,
        kind,
        frame: rand.next_int_bound(30) as f32,
    }
}

fn next(rand: &mut dyn JavaRandom, n: i32) -> i32 {
    if n <= 0 {
        0
    } else {
        rand.next_int_bound(n)
    }
}

/// IsoFire(cell, square, canBurnAnywhere, startingEnergy, setLife, isSmoke): the smoke. The square's `smoke` flag is
/// the caller's.
pub fn new_smoke(energy: i32, set_life: i32, smoke: bool, rand: &mut dyn JavaRandom) -> IsoFire {
    let mut life = 800 + next(rand, 2200);
    if set_life > 0 {
        life = set_life;
    }
    IsoFire {
        anims: vec![FireAnim {
            fire: false,
            kind: 3,
            frame: 0.0,
        }],
        life,
        life_stage: 4,
        life_stage_timer: life / 4,
        life_stage_duration: life / 4,
        energy,
        smoke,
        light_radius: 1,
        saved_update_time: -1,
        ..IsoFire::default()
    }
}

/// IsoFire(cell, square, canBurnAnywhere, startingEnergy, setLife): the fire. `vegetation` is the square's flag and
/// `floor_requirement` its floor sprite's `firerequirement` (None without a floor).
pub fn new_fire(
    energy: i32,
    set_life: i32,
    vegetation: bool,
    floor_requirement: Option<i32>,
    rand: &mut dyn JavaRandom,
) -> IsoFire {
    let anims = vec![anim(true, 1, rand)];
    let mut life = 800 + next(rand, 2200);
    if set_life > 0 {
        life = set_life;
    }
    if set_life == 0 && !vegetation {
        if let Some(requirement) = floor_requirement {
            life -= requirement * 100;
            if life < 600 {
                life = 300 + next(rand, 300);
            }
        }
    }
    let spread_delay = next(rand, life - life / 2);
    // NOT PORTED: the tutorial doubles the life and divides the spread delay
    IsoFire {
        anims,
        num_flame_particles: 1,
        life,
        spread_delay,
        spread_timer: spread_delay,
        life_stage: 0,
        life_stage_timer: life / 5,
        life_stage_duration: life / 5,
        energy: if vegetation { energy + 50 } else { energy },
        light_radius: 1,
        saved_update_time: -1,
        ..IsoFire::default()
    }
}

/// IsoFire.CanAddFire / CanAddSmoke (in single player)
pub fn can_add(q: &IsoGridSquare, can_burn_anywhere: bool) -> bool {
    !(q.objects.is_empty()
        || q.has(F::water)
        || (!can_burn_anywhere && q.has(F::burntOut))
        || q.has(F::burning)
        || q.has(F::smoke)
        || (!can_burn_anywhere && q.has(F::unflamable)))
}

/// The `firerequirement` of the floor's sprite, None without a floor.
pub fn floor_requirement(q: &IsoGridSquare, sm: &IsoSpriteManager) -> Option<i32> {
    let i = q.get_floor(sm)?;
    let sprite = q.objects[i].sprite?;
    Some(sm.sprite(sprite).firerequirement)
}

/// IsoFire.getSquaresEnergyRequirement
pub fn energy_requirement(q: &IsoGridSquare, sm: &IsoSpriteManager) -> i32 {
    let mut value = 30;
    if q.has(F::vegitation) {
        value = 15;
    }
    if !q.has(F::exterior) {
        value = 40;
    }
    floor_requirement(q, sm).unwrap_or(value)
}

impl IsoFire {
    /// zombie.iso.objects.IsoFire.save, after IsoObject.save. `calendar` is `saved_update_time` of the fire being
    /// written: the world side sets it to the calendar's time.
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.life);
        w.put_int(self.spread_delay);
        w.put_int(self.life_stage - 1);
        w.put_int(self.life_stage_timer);
        w.put_int(self.life_stage_duration);
        w.put_int(self.energy);
        w.put_int(self.num_flame_particles);
        w.put_int(self.spread_timer);
        w.put_int(self.age);
        w.put(i8::from(self.perm));
        w.put(self.light_radius as i8);
        w.put(i8::from(self.smoke));
        w.put_long(self.saved_update_time.max(0));
    }

    /// zombie.iso.objects.IsoFire.load, after IsoObject.load. The random first frames of the animations are not drawn
    /// here (the loads have no Rand): they start at 0.
    pub fn load(b: &mut ByteBuffer, world_version: i32) -> Result<IsoFire, String> {
        let mut f = IsoFire {
            life: b.get_int()?,
            spread_delay: b.get_int()?,
            life_stage: b.get_int()?,
            life_stage_timer: b.get_int()?,
            life_stage_duration: b.get_int()?,
            energy: b.get_int()?,
            num_flame_particles: b.get_int()?,
            spread_timer: b.get_int()?,
            age: b.get_int()?,
            perm: b.get()? != 0,
            light_radius: i32::from(b.get()? as u8),
            smoke: b.get()? != 0,
            saved_update_time: -1,
            ..IsoFire::default()
        };
        if world_version >= 242 {
            f.saved_update_time = b.get_long()?;
        }
        let a = |fire: bool, kind: u8| FireAnim {
            fire,
            kind,
            frame: 0.0,
        };
        if f.perm {
            f.anims = vec![a(true, 1)];
            return Ok(f);
        }
        if f.num_flame_particles == 0 {
            f.num_flame_particles = 1;
        }
        match f.life_stage {
            -1 => {
                f.life_stage = 0;
                f.anims = (0..f.num_flame_particles).map(|_| a(true, 1)).collect();
            }
            0 => {
                f.life_stage = 1;
                f.life_stage_timer = f.life_stage_duration;
                f.anims = vec![a(true, 2)];
            }
            1 => {
                f.life_stage = 2;
                f.life_stage_timer = f.life_stage_duration;
                f.anims = vec![a(false, 1), a(true, 3)];
            }
            2 => {
                f.life_stage = 3;
                f.life_stage_timer = f.life_stage_duration / 3;
                f.anims = vec![a(false, 2), a(true, 2)];
            }
            3 => {
                f.life_stage = 4;
                f.life_stage_timer = f.life_stage_duration / 3;
                f.anims = vec![a(false, 3)];
                if !f.smoke {
                    f.anims.push(a(true, 1));
                }
            }
            4 => {
                f.life_stage = 5;
                f.life_stage_timer = f.life_stage_duration / 3;
                f.anims = vec![a(false, 1)];
            }
            _ => {}
        }
        Ok(f)
    }

    /// IsoFire.setLightRadius
    fn set_light_radius(&mut self, radius: i32) {
        self.light_radius = radius;
        if self.light.is_some() {
            self.light = Some(radius);
        }
    }

    fn attach(&mut self, smoke: u8, fire: Option<u8>, rand: &mut dyn JavaRandom) {
        self.anims = vec![anim(false, smoke, rand)];
        if let Some(kind) = fire {
            self.anims.push(anim(true, kind, rand));
        }
    }

    /// IsoFire.updateFromTimer. `world` does Burn, Spread and extinctFire when they come.
    pub fn update_from_timer<E>(
        &mut self,
        timer: f32,
        rand: &mut dyn JavaRandom,
        mut world: impl FnMut(&mut IsoFire, FireStep) -> Result<(), E>,
    ) -> Result<(), E> {
        self.accum += timer;
        while self.accum > 1.0 {
            self.accum -= 1.0;
            self.age += 1;
            if self.life_stage_timer > 0 {
                self.life_stage_timer -= 1;
                if self.life_stage_timer <= 0 {
                    match self.life_stage {
                        0 => {
                            self.life_stage = 1;
                            self.life_stage_timer = self.life_stage_duration;
                            world(self, FireStep::Burn)?;
                            self.set_light_radius(5);
                        }
                        1 => {
                            self.life_stage = 2;
                            self.life_stage_timer = self.life_stage_duration;
                            self.attach(2, Some(2), rand);
                            world(self, FireStep::Burn)?;
                            self.set_light_radius(8);
                        }
                        2 => {
                            self.life_stage = 3;
                            self.life_stage_timer = self.life_stage_duration;
                            self.attach(3, Some(3), rand);
                            self.set_light_radius(12);
                        }
                        3 => {
                            self.life_stage = 4;
                            self.life_stage_timer = self.life_stage_duration / 2;
                            self.attach(2, Some(2), rand);
                            self.set_light_radius(8);
                        }
                        4 => {
                            self.life_stage = 5;
                            self.life_stage_timer = self.life_stage_duration / 2;
                            self.attach(1, None, rand);
                            self.set_light_radius(1);
                        }
                        _ => {}
                    }
                }
            }
            if self.life > 0 {
                self.life -= 1;
                if self.life_stage > 0 && self.spread_timer > 0 {
                    self.spread_timer -= 1;
                    if self.spread_timer <= 0 {
                        if self.life_stage != 5 {
                            world(self, FireStep::Spread)?;
                        }
                        self.spread_timer = self.spread_delay;
                    }
                }
                if self.energy > 0 {
                    continue;
                }
            }
            world(self, FireStep::Extinct)?;
            break;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(i32);
    impl JavaRandom for Fixed {
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            self.0 % bound
        }
        fn next_float(&mut self) -> f32 {
            0.0
        }
    }

    #[test]
    fn a_fire_grows_through_its_stages_and_dies_with_its_life() {
        // life = 800 + 200, stages of 200
        let mut f = new_fire(100, 0, false, Some(0), &mut Fixed(200));
        assert_eq!(
            (f.life, f.life_stage_duration, f.spread_delay),
            (1000, 200, 200)
        );
        let mut steps = Vec::new();
        let mut run = |f: &mut IsoFire, n: i32| {
            for _ in 0..n {
                f.update_from_timer(1.5, &mut Fixed(0), |f, s| {
                    steps.push((f.life_stage, s));
                    Ok::<(), ()>(())
                })
                .unwrap();
            }
        };
        run(&mut f, 140);
        assert_eq!((f.life_stage, f.age), (1, 209));
        run(&mut f, 550);
        assert!(steps.contains(&(1, FireStep::Burn)) && steps.contains(&(2, FireStep::Burn)));
        assert!(steps.iter().any(|s| s.1 == FireStep::Spread));
        assert_eq!(steps.last(), Some(&(5, FireStep::Extinct)));
    }

    #[test]
    fn a_save_holds_the_stage_one_less_and_a_load_moves_it_on() {
        let mut f = new_smoke(40, 400, true, &mut Fixed(0));
        f.saved_update_time = 7;
        let mut w = ByteBufferWriter::default();
        f.save(&mut w);
        let bytes = w.bytes().to_vec();
        let g = IsoFire::load(&mut ByteBuffer::wrap(&bytes), 244).unwrap();
        // saved as 3, so loaded back as 4 with a third of the duration
        assert_eq!((g.life_stage, g.life_stage_timer, g.energy), (4, 33, 40));
        assert_eq!(g.saved_update_time, 7);
    }
}
