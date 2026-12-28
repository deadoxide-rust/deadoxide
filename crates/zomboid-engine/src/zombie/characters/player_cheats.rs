//! zombie.characters.PlayerCheats with zombie.characters.CheatType: the cheat flags a save stores for a character.
use std::collections::BTreeSet;

use crate::java_nio::{ByteBuffer, ByteBufferWriter};

/// zombie.characters.CheatType names in ordinal order.
pub const CHEAT_TYPES: [&str; 25] = [
    "GodMod",
    "Invisible",
    "UnlimitedEndurance",
    "UnlimitedAmmo",
    "KnowAllRecipes",
    "UnlimitedCarry",
    "BuildCheat",
    "FarmingCheat",
    "FishingCheat",
    "HealthCheat",
    "MechanicsCheat",
    "FastMove",
    "MoveableCheat",
    "TimedActionInstant",
    "BrushTool",
    "NoClip",
    "CanSeeAll",
    "CanHearAll",
    "ZombiesDontAttack",
    "LootZed",
    "LootLog",
    "DebugContextMenu",
    "AnimalCheat",
    "AnimalExtraValues",
    "AlwaysDay",
];

/// zombie.characters.PlayerCheats: the set cheats as `CheatType` ordinals (an EnumSet, so ordered).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerCheats {
    pub cheats: BTreeSet<usize>,
}

impl PlayerCheats {
    /// PlayerCheats.isSet, by the name of the CheatType.
    pub fn is_set(&self, name: &str) -> bool {
        self.cheats
            .iter()
            .any(|&i| CHEAT_TYPES.get(i) == Some(&name))
    }
}

impl PlayerCheats {
    /// zombie.characters.PlayerCheats.save: EnumSet size followed by cheat ordinals in enum order.
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_int(self.cheats.len() as i32);
        for &ordinal in &self.cheats {
            output.put(ordinal as i8);
        }
    }

    /// zombie.characters.PlayerCheats.load: a count, then one ordinal byte per cheat, each added unconditionally
    /// (the private `set(CheatType)`). `CheatType.fromId` of an unknown id throws.
    pub fn load(&mut self, b: &mut ByteBuffer) -> Result<(), String> {
        self.cheats.clear();
        let size = b.get_int()?;
        for _ in 0..size {
            let id = b.get()?;
            let i = usize::try_from(id)
                .ok()
                .filter(|&i| i < CHEAT_TYPES.len())
                .ok_or_else(|| {
                    format!("java.lang.ArrayIndexOutOfBoundsException: Index {id} out of bounds")
                })?;
            self.cheats.insert(i);
        }
        Ok(())
    }
}
