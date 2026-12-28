//! zombie.inventory.types.Clothing: what a save stores for a worn item on top of `InventoryItem.load`.
use std::collections::BTreeMap;

use crate::java_nio::{
    read_string, write_string, BitHeaderRead, BitHeaderWrite, ByteBuffer, ByteBufferWriter,
    HeaderSize,
};

/// zombie.inventory.types.Clothing.ClothingPatch
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClothingPatch {
    pub tailor_lvl: i32,
    pub fabric_type: i32,
    pub scratch_defense: i32,
    pub bite_defense: i32,
    pub has_hole: bool,
    pub condition_gain: i32,
}

impl ClothingPatch {
    /// zombie.inventory.types.Clothing.ClothingPatch.save: seven bytes in field order.
    pub fn save(&self, w: &mut ByteBufferWriter) {
        for value in [
            self.tailor_lvl,
            self.fabric_type,
            self.scratch_defense,
            self.bite_defense,
        ] {
            w.put(value as i8);
        }
        w.put(i8::from(self.has_hole));
        w.put_short(self.condition_gain as i16);
    }

    /// zombie.inventory.types.Clothing.ClothingPatch.load
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        Ok(ClothingPatch {
            tailor_lvl: i32::from(b.get()?),
            fabric_type: i32::from(b.get()?),
            scratch_defense: i32::from(b.get()?),
            bite_defense: i32::from(b.get()?),
            has_hole: b.get()? != 0,
            condition_gain: i32::from(b.get_short()?),
        })
    }
}

/// zombie.inventory.types.Clothing, the fields its load reads. `None` leaves a field as the item script made it.
/// `bloodLevel` and `dirtyness` are recomputed from the visual afterwards (`synchWithVisual`), and
/// `lastWetnessUpdate` becomes the world age; neither is modelled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClothingSave {
    pub sprite_name: Option<String>,
    pub dirtyness: Option<f32>,
    pub blood_level: Option<f32>,
    /// The field starts at 0 and only the save changes it.
    pub wetness: f32,
    pub last_wetness_update: Option<f32>,
    /// `HashMap<Integer, ClothingPatch>`: body part index to patch (a repeated index replaces).
    pub patches: Option<BTreeMap<i32, ClothingPatch>>,
}

impl ClothingSave {
    /// zombie.inventory.types.Clothing.save: subclass fields after InventoryItem.save.
    pub fn save(&self, w: &mut ByteBufferWriter) -> Result<(), String> {
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        if let Some(sprite) = &self.sprite_name {
            bits.add_flags(1);
            write_string(w, Some(sprite));
        }
        if let Some(dirtyness) = self.dirtyness.filter(|v| *v != 0.0) {
            bits.add_flags(2);
            w.put_float(dirtyness);
        }
        if let Some(blood) = self.blood_level.filter(|v| *v != 0.0) {
            bits.add_flags(4);
            w.put_float(blood);
        }
        if self.wetness != 0.0 {
            bits.add_flags(8);
            w.put_float(self.wetness);
        }
        if let Some(update) = self.last_wetness_update.filter(|v| *v != 0.0) {
            bits.add_flags(16);
            w.put_float(update);
        }
        if let Some(patches) = &self.patches {
            bits.add_flags(32);
            w.put(patches.len() as i8);
            // java.util.HashMap<Integer, ClothingPatch> iterates buckets, starting at 16 and
            // growing to 32 after 12 entries. Colliding keys need insertion order, which the
            // loaded BTreeMap does not retain; fail instead of writing a misleading save.
            let capacity = if patches.len() > 12 { 32u32 } else { 16u32 };
            let mut ordered: Vec<_> = patches.iter().collect();
            let bucket = |part: i32| {
                let hash = part as u32;
                (hash ^ (hash >> 16)) & (capacity - 1)
            };
            ordered.sort_by_key(|(part, _)| bucket(**part));
            if ordered
                .windows(2)
                .any(|pair| bucket(*pair[0].0) == bucket(*pair[1].0))
            {
                return Err("not ported: Clothing.save patch HashMap insertion order".into());
            }
            for (part, patch) in ordered {
                w.put(*part as i8);
                patch.save(w);
            }
        }
        bits.write(w)
    }

    /// zombie.inventory.types.Clothing.load after `super.load`.
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut c = ClothingSave::default();
        let bits = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !bits.equals(0) {
            if bits.has_flags(1)? {
                c.sprite_name = Some(read_string(b)?);
            }
            if bits.has_flags(2)? {
                c.dirtyness = Some(b.get_float()?);
            }
            if bits.has_flags(4)? {
                c.blood_level = Some(b.get_float()?);
            }
            if bits.has_flags(8)? {
                c.wetness = b.get_float()?;
            }
            if bits.has_flags(16)? {
                c.last_wetness_update = Some(b.get_float()?);
            }
            if bits.has_flags(32)? {
                let patch_nbr = i32::from(b.get()?);
                for _ in 0..patch_nbr.max(0) {
                    let part_index = i32::from(b.get()?);
                    let patch = ClothingPatch::load(b)?;
                    c.patches
                        .get_or_insert_with(BTreeMap::new)
                        .insert(part_index, patch);
                }
            }
        }
        Ok(c)
    }
}
