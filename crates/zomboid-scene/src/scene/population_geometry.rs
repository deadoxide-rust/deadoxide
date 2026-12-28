//! Java MapCollisionData's native population input. These are not the
//! ordinary movement collision bits: trees/water and hoppable edges have
//! different treatment in the original population simulation.
use super::SceneState;
use zomboid_engine::zombie::iso::{
    iso_chunk::IsoChunk,
    iso_grid_square::IsoGridSquare,
    sprite_details::{iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T},
};

pub fn square_bits(square: Option<&IsoGridSquare>) -> u8 {
    let Some(sq) = square else {
        return 1;
    };
    let solid = (sq.has(F::solid) || sq.has(F::solidtrans) || sq.has_stairs())
        && !sq.has(F::water)
        && !sq.has_type(T::tree);
    let north = !sq.has(F::HoppableN)
        && (sq.has(F::collideN)
            || sq.has_type(T::doorFrN)
            || sq.has(F::DoorWallN)
            || sq.has_type(T::windowFN)
            || sq.has(F::windowN)
            || sq.has(F::WindowN));
    let west = !sq.has(F::HoppableW)
        && (sq.has(F::collideW)
            || sq.has_type(T::doorFrW)
            || sq.has(F::DoorWallW)
            || sq.has_type(T::windowFW)
            || sq.has(F::windowW)
            || sq.has(F::WindowW));
    u8::from(solid)
        | (u8::from(north) << 1)
        | (u8::from(west) << 2)
        | (u8::from(sq.has(F::water)) << 3)
        | (u8::from(sq.room.is_some()) << 4)
}

/// MapCollisionData.addChunkToWorld: exactly 64 bytes at ground level in
/// x+y*8 order, including the blocked bit for absent squares.
pub fn chunk_bits(chunk: &IsoChunk) -> [u8; 64] {
    std::array::from_fn(|i| square_bits(chunk.get_grid_square((i % 8) as i32, (i / 8) as i32, 0)))
}

impl SceneState {
    /// LoadedAreas.set, in chunk coordinates. The requested streaming window
    /// is authoritative even while individual chunks are still loading.
    pub fn population_loaded_area(&self) -> Option<[i32; 4]> {
        if let Some(stream) = &self.stream {
            let w = stream.window;
            let width = 2 * w.radius + 1;
            return Some([w.cx - w.radius, w.cy - w.radius, width, width]);
        }
        let min_x = self.chunks.iter().map(|c| c.wx).min()?;
        let min_y = self.chunks.iter().map(|c| c.wy).min()?;
        let max_x = self.chunks.iter().map(|c| c.wx).max()?;
        let max_y = self.chunks.iter().map(|c| c.wy).max()?;
        Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn population_bits_follow_original_map_collision_data() {
        assert_eq!(square_bits(None), 1);
        let mut sq = IsoGridSquare::new(0, 0, 0);
        sq.properties.set(F::solidtrans);
        sq.properties.set(F::collideN);
        sq.properties.set(F::WindowW);
        sq.room = Some(0);
        assert_eq!(square_bits(Some(&sq)), 23);
        sq.properties.set(F::HoppableN);
        sq.properties.set(F::water);
        assert_eq!(square_bits(Some(&sq)), 28);
        sq.properties.unset(F::water);
        sq.has_types |= 1u64 << T::tree.index();
        assert_eq!(square_bits(Some(&sq)), 20);
        let mut ch = IsoChunk::new(0, 0);
        ch.set_square(3, 4, 0, Some(sq));
        let bits = chunk_bits(&ch);
        assert_eq!(bits[3 + 4 * 8], 20);
        assert_eq!(bits.iter().filter(|&&b| b == 1).count(), 63);
    }
}
