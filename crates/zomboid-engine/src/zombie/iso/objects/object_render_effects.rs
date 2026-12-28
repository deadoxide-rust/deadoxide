//! zombie.iso.objects.ObjectRenderEffects: how far the corners of a sprite are moved by the wind (one set of effects
//! shared by all plants), by a hit on a tree or a door and by something moving through a plant.
//! The dynamic effects are named by a handle instead of an object reference, and the object an effect belongs to by
//! what the class reads of it ([`EffectParent`]). Not ported: `updateOLD` (nothing calls it).
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::weather::climate_manager::{clamp01, clerp};

/// ObjectRenderEffects.EFFECTS_COUNT / TYPE_COUNT
pub const EFFECTS_COUNT: usize = 15;
pub const TYPE_COUNT: usize = 3;

/// zombie.iso.objects.RenderEffectType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderEffectType {
    HitTreeShudder,
    VegetationRustle,
    HitDoor,
}

/// An entry of WIND_EFFECTS (`tree` false) or WIND_EFFECTS_TREES: what `getNextWindEffect` returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindEffect {
    pub tree: bool,
    pub id: usize,
    pub index: usize,
}

/// The wind effects of both tables together: how many slots `WindEffect::slot` numbers.
pub const WIND_SLOTS: usize = 2 * TYPE_COUNT * EFFECTS_COUNT;
/// What the renderer's table holds: the wind effects, then the ones of single objects (hit trees and doors). A sprite
/// names its slot + 1 in a byte.
pub const EFFECT_SLOTS: usize = 255;

impl WindEffect {
    /// The place of the effect among all of them (the plants', then the trees').
    pub fn slot(self) -> usize {
        (usize::from(self.tree) * TYPE_COUNT + self.id) * EFFECTS_COUNT + self.index
    }
    pub fn of_slot(slot: usize) -> Self {
        let row = slot / EFFECTS_COUNT;
        WindEffect {
            tree: row >= TYPE_COUNT,
            id: row % TYPE_COUNT,
            index: slot % EFFECTS_COUNT,
        }
    }
}

/// What `getNew` reads of the object an effect belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectParent {
    /// IsoObject.getWindRenderEffects
    pub wind: Option<WindEffect>,
    /// `parent instanceof IsoTree`: its size
    pub tree_size: Option<i32>,
    /// IsoObject.getObjectRenderEffects
    pub current: Option<u32>,
}

/// What the class reads of the rest of the game in a frame.
#[derive(Clone, Copy, Debug)]
pub struct EffectsEnv {
    /// GameTime.getInstance().getMultiplier()
    pub multiplier: f32,
    /// ClimateManager.getWindTickFinal() and getWindAngleIntensity()
    pub wind_tick_final: f64,
    pub wind_angle_intensity: f32,
    /// Core.getOptionDoWindSpriteEffects and getOptionDoDoorSpriteEffects
    pub do_wind_sprite_effects: bool,
    pub do_door_sprite_effects: bool,
}

/// zombie.iso.objects.ObjectRenderEffects, one effect. Corners in order 1..4, x then y.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectRenderEffects {
    /// `x1, y1, .. x4, y4`
    pub offsets: [f64; 8],
    /// `tx1, ty1, ..` and `lx1, ly1, ..`
    target: [f64; 8],
    last: [f64; 8],
    cur_time: f32,
    max_time: f32,
    total_time: f32,
    total_max_time: f32,
    type_: Option<RenderEffectType>,
    parent: Option<EffectParent>,
    finish: bool,
    is_tree: bool,
    is_big: bool,
    gust: bool,
    wind_type: i32,
}

impl Default for ObjectRenderEffects {
    /// zombie.iso.objects.ObjectRenderEffects()
    fn default() -> Self {
        ObjectRenderEffects {
            offsets: [0.0; 8],
            target: [0.0; 8],
            last: [0.0; 8],
            cur_time: 0.0,
            max_time: 0.0,
            total_time: 0.0,
            total_max_time: 0.0,
            type_: None,
            parent: None,
            finish: false,
            is_tree: false,
            is_big: false,
            gust: false,
            wind_type: 1,
        }
    }
}

impl ObjectRenderEffects {
    /// zombie.iso.objects.ObjectRenderEffects.reset: `gust`, `windType` and `type` stay.
    fn reset(&mut self) {
        self.parent = None;
        self.finish = false;
        self.is_big = false;
        self.is_tree = false;
        self.cur_time = 0.0;
        self.max_time = 0.0;
        self.total_time = 0.0;
        self.total_max_time = 0.0;
        self.offsets = [0.0; 8];
        self.target = [0.0; 8];
        self.swap_target_to_last();
    }

    /// zombie.iso.objects.ObjectRenderEffects.update(): false when the effect is over. `parent_wind`: the offsets of
    /// `parent.getWindRenderEffects()`, for a parent that has them.
    fn update<R: JavaRandom>(
        &mut self,
        parent_wind: Option<[f64; 8]>,
        env: &EffectsEnv,
        rand: &mut RandAbstract<R>,
    ) -> bool {
        self.cur_time += 1.0 * env.multiplier;
        self.total_time += 1.0 * env.multiplier;
        if self.cur_time > self.max_time {
            if self.finish {
                return false;
            }
            self.cur_time = 0.0;
            self.swap_target_to_last();
            let t = clamp01(self.total_time / self.total_max_time);
            let ti = 1.0 - t;
            let over = self.total_time > self.total_max_time;
            match self.type_ {
                Some(RenderEffectType::HitTreeShudder) => {
                    if over {
                        self.max_time = 10.0;
                        self.target[0] = 0.0;
                        self.target[2] = 0.0;
                        self.finish = true;
                    } else {
                        self.max_time = (3.0 + 15.0 * t) * 1.0;
                        let x = f64::from(if self.is_big {
                            rand.next_float(-0.01 + -0.08 * ti, 0.01 + 0.08 * ti)
                        } else {
                            rand.next_float(-0.02 + -0.16 * ti, 0.02 + 0.16 * ti)
                        });
                        self.target[0] = x;
                        self.target[2] = x;
                    }
                }
                Some(RenderEffectType::VegetationRustle) => {
                    if over {
                        self.max_time = 3.0;
                        self.target[0] = 0.0;
                        self.target[2] = 0.0;
                        self.finish = true;
                    } else {
                        self.max_time = (2.0 + 6.0 * t) * 1.0;
                        let by = if self.is_big { 0.00625f32 } else { 0.015 };
                        let mut x = f64::from(rand.next_float(-by, by));
                        let mut y = f64::from(rand.next_float(-by, by));
                        if env.wind_tick_final < 0.15 {
                            x *= 0.6;
                            y *= 0.6;
                        }
                        self.target[..4].copy_from_slice(&[x, y, x, y]);
                    }
                }
                Some(RenderEffectType::HitDoor) => {
                    if over {
                        self.max_time = 3.0;
                        self.target[0] = 0.0;
                        self.target[2] = 0.0;
                        self.finish = true;
                    } else {
                        self.max_time = (1.0 + 2.0 * t) * 1.0;
                        let x = f64::from(rand.next_float(-0.005, 0.005));
                        let y = f64::from(rand.next_float(-0.0075, 0.0075));
                        self.target = [x, y, x, y, x, y, x, y];
                    }
                }
                // a switch on a null type throws; every caller sets one
                None => self.finish = true,
            }
        }
        self.lerp_all(self.cur_time / self.max_time);
        if let Some(wind) = parent_wind.filter(|_| env.do_wind_sprite_effects) {
            self.add(&wind);
        }
        true
    }

    /// zombie.iso.objects.ObjectRenderEffects.update(float wind, float angle): a shared wind effect.
    fn update_wind<R: JavaRandom>(
        &mut self,
        mut wind: f32,
        angle: f32,
        env: &EffectsEnv,
        rand: &mut RandAbstract<R>,
    ) {
        self.cur_time += 1.0 * env.multiplier;
        if self.cur_time < self.max_time {
            self.lerp_all(self.cur_time / self.max_time);
            return;
        }
        self.swap_target_to_last();
        if self.is_tree {
            let mut skew = 0.0f32;
            let mut skew_y = 0.04f32;
            if self.wind_type == 1 {
                skew = 0.6;
                wind = if wind <= 0.08 {
                    0.0
                } else {
                    (wind - 0.08) / 0.92
                };
            } else if self.wind_type == 2 {
                skew = 0.3;
                skew_y = 0.06;
                wind = if wind <= 0.15 {
                    0.0
                } else {
                    (wind - 0.15) / 0.85
                };
            } else if self.wind_type == 3 {
                skew = 0.15;
                wind = if wind <= 0.3 { 0.0 } else { (wind - 0.3) / 0.7 };
            }
            let wind_inv = clamp01(1.0 - wind);
            self.cur_time = 0.0;
            self.max_time = rand.next_float(20.0 + 100.0 * wind_inv, 70.0 + 200.0 * wind_inv) * 1.0;
            if wind <= 0.01 || !env.do_wind_sprite_effects {
                self.target[..4].fill(0.0);
                return;
            }
            let wind_shake_mod = 0.6 * wind + 0.4 * (wind * wind);
            let mut x;
            if self.gust {
                x = f64::from(rand.next_float(-0.1 + 0.6 * wind, 1.0) * angle);
                if rand.next_float(0.0, 1.0) > rand.next_float(0.0, 0.75 * wind) {
                    self.gust = false;
                }
            } else {
                x = f64::from(rand.next_float(-0.1, 0.2) * angle);
                self.gust = true;
            }
            x *= f64::from(skew * wind_shake_mod);
            self.target[0] = x;
            self.target[2] = x;
            for corner in [1, 3] {
                let mut y = f64::from(rand.next_float(-1.0, 1.0));
                y *= 0.01 + f64::from(skew_y * wind_shake_mod);
                self.target[corner] = y;
            }
        } else {
            let mut skew = 0.0f32;
            if self.wind_type == 1 {
                skew = 0.575;
                wind = if wind <= 0.02 {
                    0.0
                } else {
                    (wind - 0.02) / 0.98
                };
            } else if self.wind_type == 2 {
                skew = 0.375;
                wind = if wind <= 0.2 { 0.0 } else { (wind - 0.2) / 0.8 };
            } else if self.wind_type == 3 {
                skew = 0.175;
                wind = if wind <= 0.6 { 0.0 } else { (wind - 0.6) / 0.4 };
            }
            let wind_inv = clamp01(1.0 - wind);
            self.cur_time = 0.0;
            self.max_time = rand.next_float(20.0 + 50.0 * wind_inv, 60.0 + 100.0 * wind_inv) * 1.0;
            if wind <= 0.05 || !env.do_wind_sprite_effects {
                self.target[..4].fill(0.0);
                return;
            }
            let wind_shake_mod = 0.55 * wind + 0.45 * (wind * wind);
            let mut x;
            if self.gust {
                x = f64::from(rand.next_float(-0.1 + 0.9 * wind, 1.0) * angle);
                if rand.next_float(0.0, 1.0) > rand.next_float(0.0, 0.95 * wind) {
                    self.gust = false;
                }
            } else {
                x = f64::from(rand.next_float(-0.1, 0.2) * angle);
                self.gust = true;
            }
            x *= f64::from(0.025 + skew * wind_shake_mod);
            self.target[0] = x;
            self.target[2] = x;
            for corner in [1, 3] {
                self.target[corner] = if wind > 0.5 {
                    f64::from(rand.next_float(-1.0, 1.0)) * f64::from(0.05 * wind_shake_mod)
                } else {
                    0.0
                };
            }
        }
    }

    /// zombie.iso.objects.ObjectRenderEffects.lerpAll
    fn lerp_all(&mut self, t: f32) {
        for i in 0..8 {
            self.offsets[i] = f64::from(clerp(t, self.last[i] as f32, self.target[i] as f32));
        }
    }

    /// zombie.iso.objects.ObjectRenderEffects.swapTargetToLast
    fn swap_target_to_last(&mut self) {
        self.last = self.target;
    }

    /// zombie.iso.objects.ObjectRenderEffects.add
    fn add(&mut self, other: &[f64; 8]) {
        for (a, b) in self.offsets.iter_mut().zip(other) {
            *a += b;
        }
    }
}

/// The class's statics.
#[derive(Clone, Debug, Default)]
pub struct ObjectRenderEffectsStatics {
    /// WIND_EFFECTS and WIND_EFFECTS_TREES, by wind type (empty until `init`)
    wind_effects: Vec<[ObjectRenderEffects; EFFECTS_COUNT]>,
    wind_effects_trees: Vec<[ObjectRenderEffects; EFFECTS_COUNT]>,
    wind_count: usize,
    wind_count_tree: usize,
    /// DYNAMIC_EFFECTS, each with its handle
    dynamic: Vec<(u32, ObjectRenderEffects)>,
    next_handle: u32,
    /// `pool`: a reused effect keeps its `gust`
    pool: Vec<ObjectRenderEffects>,
    random_rustle: Option<ObjectRenderEffects>,
    random_rustle_time: f32,
    random_rustle_total_time: f32,
    random_rustle_target: usize,
    random_rustle_type: usize,
}

impl ObjectRenderEffectsStatics {
    /// zombie.iso.objects.ObjectRenderEffects.init, not on a server: new wind effects, at rest.
    pub fn init(&mut self) {
        let make = |tree: bool| {
            (0..TYPE_COUNT)
                .map(|id| {
                    std::array::from_fn(|_| ObjectRenderEffects {
                        is_tree: tree,
                        wind_type: id as i32 + 1,
                        ..Default::default()
                    })
                })
                .collect()
        };
        self.wind_effects = make(false);
        self.wind_effects_trees = make(true);
        self.dynamic.clear();
        self.wind_count = 0;
        self.wind_count_tree = 0;
        self.random_rustle = None;
        self.random_rustle_time = 0.0;
        self.random_rustle_total_time = 0.0;
        self.random_rustle_target = 0;
    }

    /// zombie.iso.objects.ObjectRenderEffects.getNextWindEffect: the next of the 15 effects of a wind type (1..=3).
    pub fn get_next_wind_effect(
        &mut self,
        wind_type: i32,
        is_tree_like: bool,
    ) -> Option<WindEffect> {
        let id = usize::try_from(wind_type.wrapping_sub(1)).ok()?;
        if id >= TYPE_COUNT {
            return None;
        }
        let count = if is_tree_like {
            &mut self.wind_count_tree
        } else {
            &mut self.wind_count
        };
        *count += 1;
        if *count >= EFFECTS_COUNT {
            *count = 0;
        }
        Some(WindEffect {
            tree: is_tree_like,
            id,
            index: *count,
        })
    }

    /// The offsets (`x1, y1, .. x4, y4`) of a wind effect; at rest before `init`.
    pub fn wind_offsets(&self, w: WindEffect) -> [f64; 8] {
        let table = if w.tree {
            &self.wind_effects_trees
        } else {
            &self.wind_effects
        };
        table.get(w.id).map_or([0.0; 8], |t| t[w.index].offsets)
    }

    /// The offsets of every wind effect, by `WindEffect::slot`, as the renderer takes them; the other slots are at rest.
    pub fn wind_table(&self) -> [[f32; 8]; EFFECT_SLOTS] {
        std::array::from_fn(|slot| {
            if slot >= WIND_SLOTS {
                return [0.0; 8];
            }
            self.wind_offsets(WindEffect::of_slot(slot))
                .map(|v| v as f32)
        })
    }

    /// DYNAMIC_EFFECTS: the handle and the offsets of each effect that is not over.
    pub fn dynamic(&self) -> impl Iterator<Item = (u32, [f64; 8])> + '_ {
        self.dynamic.iter().map(|(h, e)| (*h, e.offsets))
    }

    /// zombie.iso.objects.ObjectRenderEffects.getNew with `dontAdd` false: the handle of the effect, or None for a
    /// door with its option off. `reuse_equal_type`: an effect of the same type the object already has starts again.
    pub fn get_new<R: JavaRandom>(
        &mut self,
        parent: Option<EffectParent>,
        t: RenderEffectType,
        reuse_equal_type: bool,
        env: &EffectsEnv,
        rand: &mut RandAbstract<R>,
    ) -> Option<u32> {
        if t == RenderEffectType::HitDoor && !env.do_door_sprite_effects {
            return None;
        }
        let reused = parent
            .and_then(|p| p.current)
            .filter(|_| reuse_equal_type)
            .and_then(|h| {
                self.dynamic
                    .iter()
                    .position(|(o, e)| *o == h && e.type_ == Some(t))
            });
        if let Some(at) = reused {
            let e = &mut self.dynamic[at].1;
            start(e, parent, t, rand);
            return Some(self.dynamic[at].0);
        }
        let mut e = self.pool.pop().unwrap_or_default();
        start(&mut e, parent, t, rand);
        if let Some(wind) = parent
            .and_then(|p| p.wind)
            .filter(|_| env.do_wind_sprite_effects)
        {
            e.offsets = self.wind_offsets(wind);
        }
        self.next_handle += 1;
        self.dynamic.push((self.next_handle, e));
        Some(self.next_handle)
    }

    /// zombie.iso.objects.ObjectRenderEffects.updateStatic, once a frame. Returns the handles of the dynamic effects
    /// that ended (`parent.removeRenderEffect` is the caller's).
    pub fn update_static<R: JavaRandom>(
        &mut self,
        env: &EffectsEnv,
        rand: &mut RandAbstract<R>,
    ) -> Vec<u32> {
        let wind = env.wind_tick_final as f32;
        let angle = if env.wind_angle_intensity < 0.0 {
            -1.0
        } else {
            1.0
        };
        for (plants, trees) in self
            .wind_effects
            .iter_mut()
            .zip(&mut self.wind_effects_trees)
        {
            for r in plants.iter_mut().chain(trees) {
                r.update_wind(wind, angle, env, rand);
            }
        }
        self.random_rustle_time += 1.0 * env.multiplier;
        if self.random_rustle_time > self.random_rustle_total_time && self.random_rustle.is_none() {
            let wind_inv = 1.0 - wind;
            let mut rustle = self.pool.pop().unwrap_or_default();
            start(&mut rustle, None, RenderEffectType::VegetationRustle, rand);
            rustle.is_big = false;
            if wind > 0.45 && rand.next_float(0.0, 1.0) < rand.next_float(0.0, 0.8 * wind) {
                rustle.is_big = true;
            }
            self.random_rustle = Some(rustle);
            self.random_rustle_type = rand.next(TYPE_COUNT as i32) as usize;
            self.random_rustle_target = rand.next(EFFECTS_COUNT as i32) as usize;
            self.random_rustle_time = 0.0;
            self.random_rustle_total_time =
                rand.next_float(400.0 + 400.0 * wind_inv, 1200.0 + 3200.0 * wind_inv);
        }
        if let Some(mut rustle) = self.random_rustle.take() {
            if rustle.update(None, env, rand) {
                if let Some(t) = self.wind_effects_trees.get_mut(self.random_rustle_type) {
                    t[self.random_rustle_target].add(&rustle.offsets);
                }
                self.random_rustle = Some(rustle);
            } else {
                rustle.reset();
                self.pool.push(rustle);
            }
        }
        let mut ended = Vec::new();
        for i in (0..self.dynamic.len()).rev() {
            let wind = self.dynamic[i].1.parent.and_then(|p| p.wind);
            let wind = wind.map(|w| self.wind_offsets(w));
            if !self.dynamic[i].1.update(wind, env, rand) {
                let (handle, mut e) = self.dynamic.remove(i);
                ended.push(handle);
                e.reset();
                self.pool.push(e);
            }
        }
        ended
    }
}

/// The part of `getNew` every effect goes through: the type, the owner and how long it lasts.
fn start<R: JavaRandom>(
    e: &mut ObjectRenderEffects,
    parent: Option<EffectParent>,
    t: RenderEffectType,
    rand: &mut RandAbstract<R>,
) {
    e.type_ = Some(t);
    e.parent = parent;
    e.finish = false;
    e.is_big = false;
    e.total_time = 0.0;
    match t {
        RenderEffectType::HitTreeShudder => {
            e.total_max_time = rand.next_float(45.0, 60.0) * 1.0;
        }
        RenderEffectType::VegetationRustle => {
            e.total_max_time = rand.next_float(45.0, 60.0) * 1.0;
            if let Some(size) = parent.and_then(|p| p.tree_size) {
                e.is_tree = true;
                e.is_big = size > 4;
            }
        }
        RenderEffectType::HitDoor => {
            e.total_max_time = rand.next_float(15.0, 30.0) * 1.0;
        }
    }
}
