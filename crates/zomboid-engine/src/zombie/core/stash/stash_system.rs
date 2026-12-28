//! zombie.core.stash.StashSystem: which annotated-map stashes can still spawn, as `map_meta.bin` stores them.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// zombie.core.stash.StashBuilding
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StashBuilding {
    pub stash_name: String,
    pub building_x: i32,
    pub building_y: i32,
}

impl StashBuilding {
    fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        Ok(StashBuilding {
            stash_name: read_string(b)?,
            building_x: b.get_int()?,
            building_y: b.get_int()?,
        })
    }

    fn save(&self, output: &mut ByteBufferWriter) {
        write_string(output, Some(&self.stash_name));
        output.put_int(self.building_x);
        output.put_int(self.building_y);
    }
}

/// zombie.core.stash.StashSystem, the saved lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StashSystem {
    pub possible_stashes: Vec<StashBuilding>,
    pub buildings_to_do: Vec<StashBuilding>,
    pub already_read_map: Vec<String>,
}

impl StashSystem {
    /// zombie.core.stash.StashSystem.load: the three lists replace what `init()` built (`stash::Stash::init_all_stashes`
    /// from the `StashDescriptions` Lua table, not called here).
    pub fn load(b: &mut ByteBuffer, _world_version: i32) -> Result<Self, String> {
        let mut s = StashSystem::default();
        for _ in 0..b.get_int()? {
            s.possible_stashes.push(StashBuilding::load(b)?);
        }
        for _ in 0..b.get_int()? {
            s.buildings_to_do.push(StashBuilding::load(b)?);
        }
        for _ in 0..b.get_int()? {
            s.already_read_map.push(read_string(b)?);
        }
        Ok(s)
    }

    /// zombie.core.stash.StashSystem.save, with `allStashes` made (`IsoMetaGrid::save_world_lists` has its null).
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.possible_stashes.len() as i32);
        for stash_building in &self.possible_stashes {
            stash_building.save(output);
        }
        output.put_int(self.buildings_to_do.len() as i32);
        for stash_building in &self.buildings_to_do {
            stash_building.save(output);
        }
        output.put_int(self.already_read_map.len() as i32);
        for name in &self.already_read_map {
            write_string(output, Some(name));
        }
    }

    /// zombie.core.stash.StashSystem.visitedBuilding, in single player: the stashes strictly inside the building's bounds
    /// can no longer be chosen.
    pub fn visited_building(&mut self, def: &crate::zombie::iso::building_def::BuildingDef) {
        self.possible_stashes.retain(|stash| {
            !(stash.building_x > def.x
                && stash.building_x < def.x2
                && stash.building_y > def.y
                && stash.building_y < def.y2)
        });
    }

    /// zombie.core.stash.StashSystem.isStashBuilding: a stash of possibleStashes, then of buildingsToDo, lies strictly
    /// inside the building's bounds.
    pub fn is_stash_building(&self, def: &crate::zombie::iso::building_def::BuildingDef) -> bool {
        let inside = |s: &StashBuilding| {
            s.building_x > def.x
                && s.building_x < def.x2
                && s.building_y > def.y
                && s.building_y < def.y2
        };
        self.possible_stashes.iter().any(inside) || self.buildings_to_do.iter().any(inside)
    }
}
