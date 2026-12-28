//! zombie.world.scripts.VersionHash: the string a script's `getVersion` builds, and its 64-bit hash.
use sha2::{Digest, Sha256};

/// zombie.world.scripts.VersionHash
#[derive(Clone, Debug, Default)]
pub struct VersionHash {
    to_hash: String,
}

impl VersionHash {
    /// zombie.world.scripts.VersionHash.reset
    pub fn reset(&mut self) {
        self.to_hash.clear();
    }

    /// zombie.world.scripts.VersionHash.add(String) for a non-null element.
    pub fn add(&mut self, element: &str) {
        self.to_hash.push_str(element);
    }

    /// zombie.world.scripts.VersionHash.isEmpty
    pub fn is_empty(&self) -> bool {
        self.to_hash.is_empty()
    }

    /// zombie.world.scripts.VersionHash.getHash: Guava `Hashing.sha256().hashString(s, UTF_8).asLong()`, the first
    /// eight digest bytes as a little-endian long.
    pub fn get_hash(&self) -> i64 {
        let digest = Sha256::digest(self.to_hash.as_bytes());
        let mut first = [0u8; 8];
        first.copy_from_slice(&digest[..8]);
        i64::from_le_bytes(first)
    }
}
