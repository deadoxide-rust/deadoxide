//! zombie.core.random.PZSeedGenerator: where the generators of a run get their seeds.
//!
//! The original seeds from SecureRandom, a different world every run. The engine has no entropy of its own: a playing
//! client gives it once (`set_entropy`), and until then every seed is the fixed one its caller names, which is what the
//! probes, the tests and the headless shots compare with.
use std::sync::atomic::{AtomicU64, Ordering};

/// 0: none given, the seeds are the fixed ones
static ENTROPY: AtomicU64 = AtomicU64::new(0);

/// Gives this run its entropy, before anything draws.
pub fn set_entropy(entropy: u64) {
    ENTROPY.store(entropy | 1, Ordering::Relaxed);
}

/// zombie.core.random.PZSeedGenerator.generateSeed: the seed of one more generator, or `fixed` without entropy.
pub fn seed(fixed: i64) -> i64 {
    if ENTROPY.load(Ordering::Relaxed) == 0 {
        return fixed;
    }
    mix(ENTROPY.fetch_add(0x9e37_79b9_7f4a_7c16, Ordering::Relaxed)) as i64
}

/// `seed` for the CellularAutomatonRNG, which takes four bytes.
pub fn seed_bytes(fixed: [u8; 4]) -> [u8; 4] {
    ((seed(i64::from(u32::from_be_bytes(fixed))) & 0xffff_ffff) as u32).to_be_bytes()
}

/// The output function of SplitMix64
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `set_entropy` itself is process-wide and would unseat the fixed seeds of the tests beside this one
    #[test]
    fn without_entropy_the_seeds_are_the_fixed_ones() {
        assert_eq!(seed(12345), 12345);
        assert_eq!(seed_bytes([0, 0, 0, 2]), [0, 0, 0, 2]);
        assert_eq!(seed_bytes([0xff, 1, 2, 3]), [0xff, 1, 2, 3]);
    }

    #[test]
    fn neighbouring_states_give_unrelated_seeds() {
        assert!((mix(1) ^ mix(3)).count_ones() > 16);
    }
}
