//! What the player's body reads of the square it stands on.
use super::Scene;
use zomboid_engine::zombie::characters::body_damage::body_sim::SquareFacts;
use zomboid_engine::zombie::core::math::pz_math::coorddivision;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;

/// zombie.iso.CorpseCount.maxCorpseCount
const MAX_CORPSE_COUNT: i32 = 25;

impl Scene {
    /// The index of `square.getBuilding()` in `IsoMetaGrid::iso_buildings`
    pub fn building_at(&self, (x, y, z): (i32, i32, i32)) -> Option<usize> {
        let st = self.state.as_ref()?;
        let room = st.get_grid_square(x, y, z)?.room?;
        Some(st.world.meta_grid.iso_rooms.get(room)?.building)
    }

    /// `square.getRoom()`, as its index in `IsoMetaGrid::iso_rooms`
    pub fn room_at(&self, (x, y, z): (i32, i32, i32)) -> Option<usize> {
        self.state.as_ref()?.get_grid_square(x, y, z)?.room
    }

    pub fn body_square(&self, (x, y, z): (i32, i32, i32)) -> Option<SquareFacts> {
        let sq = self.state.as_ref()?.get_grid_square(x, y, z)?;
        Some(SquareFacts {
            in_room: sq.room.is_some(),
            have_roof: sq.have_roof,
            z,
        })
    }

    /// zombie.iso.CorpseCount.getCorpseCount(IsoGameCharacter): the corpses of the nine chunks around on this level, in
    /// this building or, out of one, of all. `zombies` are the squares of the zombies that count too, when the sandbox's
    /// ZombieHealthImpact is on. The original keeps the counts as corpses come and go; here they are counted.
    pub fn corpse_count(
        &self,
        (x, y, z): (i32, i32, i32),
        zombies: Option<&[(i32, i32, i32)]>,
    ) -> i32 {
        let building = self.building_at((x, y, z));
        self.corpse_count_around(
            (coorddivision(x, 8), coorddivision(y, 8), z),
            building,
            zombies,
        )
    }

    /// zombie.iso.CorpseCount.getCorpseCount(wx, wy, z, building)
    pub fn corpse_count_around(
        &self,
        (wx, wy, z): (i32, i32, i32),
        building: Option<usize>,
        zombies: Option<&[(i32, i32, i32)]>,
    ) -> i32 {
        let Some(st) = self.state.as_ref() else {
            return 0;
        };
        let mut count = 0;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(ci) = st.chunk_index.get(&(wx + dx, wy + dy)) else {
                    continue;
                };
                for i in 0..64 {
                    let Some(sq) = st.chunks[*ci].get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    let bodies = sq
                        .save
                        .as_ref()
                        .map_or(0, |s| s.static_moving_objects.len() as i32);
                    let of =
                        |room: usize| st.world.meta_grid.iso_rooms.get(room).map(|r| r.building);
                    if bodies > 0 && (building.is_none() || sq.room.and_then(of) == building) {
                        count += bodies;
                    }
                }
                if count >= MAX_CORPSE_COUNT {
                    return count;
                }
            }
        }
        // around the chunk's corner, as written
        let (cx, cy) = (wx * 8, wy * 8);
        for &(zx, zy, zz) in zombies.into_iter().flatten() {
            if zz == z
                && (zx - cx).abs() <= 12
                && (zy - cy).abs() <= 12
                && self.building_at((zx, zy, zz)) == building
            {
                count += 1;
                if count >= MAX_CORPSE_COUNT {
                    return count;
                }
            }
        }
        count
    }
}
