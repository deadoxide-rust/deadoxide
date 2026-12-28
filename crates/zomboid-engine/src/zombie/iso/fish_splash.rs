//! zombie.iso.IsoGridSquare.WaterSplashData and zombie.iso.FishSplashSoundManager: the splashes on the water, and the
//! sound of the six nearest.
//! NOT PORTED: their picture (IsoGridSquare.renderFishSplash); its part of the clock (`WaterSplashData.update`) runs.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::zombie::audio::zombie_sounds::SoundSlots;

type Square = (i32, i32, i32);

/// zombie.iso.IsoGridSquare.WaterSplashData
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSplash {
    pub dx: f32,
    pub dy: f32,
    pub frame: f32,
    pub size: f32,
    pub is_big: bool,
    /// Of 16 small pictures and two times 32 big ones
    pub frame_count: i32,
    pub frame_cache_shift: i32,
    un_paused: f32,
}

impl WaterSplash {
    /// `size`: 0.5, or a small splash's Rand.Next(0.25F, 0.75F); `big`: a big one's Rand.Next(2)
    fn new((dx, dy): (f32, f32), size: f32, big: Option<i32>, un_paused: f32) -> WaterSplash {
        WaterSplash {
            dx,
            dy,
            frame: 0.0,
            size,
            is_big: big.is_some(),
            frame_count: if big.is_some() { 32 } else { 16 },
            frame_cache_shift: big.map_or(0, |i| 16 + 32 * i),
            un_paused,
        }
    }

    /// WaterSplashData.update, in a frame that is not paused; false once it is over
    fn update(&mut self, un_paused: f32) -> bool {
        if un_paused < self.un_paused {
            self.un_paused = 0.0;
        }
        if un_paused > self.un_paused {
            self.frame += 0.0166f32 * (un_paused - self.un_paused);
            self.un_paused = un_paused;
        }
        self.frame <= 1.0
    }
}

/// A chunk's water squares, and those of them where a shoal is
#[derive(Clone, Debug, Default)]
pub struct Water {
    pub squares: Vec<(i32, i32)>,
    pub shoals: Vec<(i32, i32)>,
}

/// The splashes of a world
#[derive(Clone, Debug)]
pub struct Splashes {
    /// The splashing squares; a square without one is not in it
    pub squares: BTreeMap<Square, WaterSplash>,
    /// IsoCamera.frameState.unPausedAccumulator
    un_paused: f32,
    /// FishSplashSoundManager.squares
    heard: Vec<Square>,
    slots: SoundSlots,
    /// The water of the chunks looked at, for the seed of the shoals
    pub water: HashMap<(i32, i32), Water>,
    pub seed: i32,
}

impl Default for Splashes {
    fn default() -> Self {
        Splashes {
            squares: BTreeMap::new(),
            un_paused: 0.0,
            heard: Vec::new(),
            slots: SoundSlots::new(6, 3000),
            water: HashMap::new(),
            seed: -1,
        }
    }
}

impl Splashes {
    /// A frame that is not paused, `multiplier` long
    pub fn advance(&mut self, multiplier: f32) {
        self.un_paused += multiplier;
        if self.un_paused >= f32::MAX {
            self.un_paused = 0.0;
        }
        let now = self.un_paused;
        self.squares.retain(|_, s| s.update(now));
    }

    /// The chunks that left take what is known of them along
    pub fn keep(&mut self, chunks: &BTreeSet<(i32, i32)>, seed: i32) {
        if self.seed != seed {
            self.water.clear();
            self.seed = seed;
        }
        self.water.retain(|c, _| chunks.contains(c));
    }

    /// IsoGridSquare.startWaterSplash(isBigSplash, dx, dy) of a square some player has seen
    pub fn start(&mut self, at: Square, d: (f32, f32), size: f32, big: Option<i32>) {
        let splash = WaterSplash::new(d, size, big, self.un_paused);
        self.squares.insert(at, splash);
        if !self.heard.contains(&at) {
            self.heard.push(at);
        }
    }

    /// FishSplashSoundManager.update: the squares that play "FishBreath" now. `distance_sq`:
    /// FMODParameterUtils.getClosestListenerDistanceSquared
    pub fn sounds(&mut self, now: i64, distance_sq: impl Fn([f32; 3]) -> f32) -> Vec<Square> {
        let far = |q: &Square| distance_sq([q.0 as f32 + 0.5, q.1 as f32 + 0.5, q.2 as f32]);
        let mut squares = std::mem::take(&mut self.heard);
        squares.sort_by(|a, b| far(a).total_cmp(&far(b)));
        let near = squares.iter().enumerate();
        let near = near.map(|(i, q)| (i, far(q), far(q) <= 400.0)).collect();
        let play = self.slots.update(near, now);
        play.into_iter().map(|i| squares[i]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_splash_lasts_a_second_and_the_six_nearest_are_heard() {
        let mut s = Splashes::default();
        for x in 0..30 {
            s.start((x, 0, 0), (0.0, 0.0), 0.5, None);
        }
        let from_origin = |[x, y, _]: [f32; 3]| x * x + y * y;
        let first: Vec<i32> = s.sounds(5000, from_origin).iter().map(|q| q.0).collect();
        assert_eq!(first, [0, 1, 2, 3, 4, 5]);
        s.start((1, 0, 0), (0.0, 0.0), 0.5, None);
        assert!(s.sounds(7999, from_origin).is_empty());
        // too far to be heard, though a slot is free
        s.start((21, 0, 0), (0.0, 0.0), 0.5, None);
        assert!(s.sounds(8000, from_origin).is_empty());
        // 60 thirtieths of 0.0166 are not yet 1; 61 are
        (0..60).for_each(|_| s.advance(1.0));
        assert_eq!(s.squares.len(), 30);
        s.advance(1.0);
        assert!(s.squares.is_empty());
    }
}
