//! The item subclasses of package `zombie.inventory.types`: each holds what its `load` reads after
//! `InventoryItem.load`.
pub mod alarm_clock;
pub mod clothing;
pub mod food;
pub mod hand_weapon;
pub mod literature;
pub mod moveable;

use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::radio::devices::device_data::DeviceData;
use crate::zombie::world_map::symbols::world_map_symbols::SavedSymbols;

/// zombie.inventory.types.Key, the saved fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeySave {
    /// `None` where the save holds -1 (`Key.setKeyId(-1)` then draws a new id from `Rand`: `InventoryItem::load` does
    /// when its factory gives a Rand, see `ItemFactory::rand_next`).
    pub key_id: Option<i32>,
    pub number_of_key: i8,
}

impl KeySave {
    /// zombie.inventory.types.Key.save after `super.save`
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.key_id.unwrap_or(-1));
        w.put(self.number_of_key);
    }

    /// zombie.inventory.types.Key.load after `super.load`.
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let key_id = b.get_int()?;
        Ok(KeySave {
            key_id: (key_id != -1).then_some(key_id),
            number_of_key: b.get()?,
        })
    }
}

/// zombie.inventory.types.InventoryContainer (a bag), the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct InventoryContainerSave {
    /// `setWeightReduction`: clamped to [0, 100].
    pub weight_reduction: i32,
    pub container: ItemContainer,
}

impl InventoryContainerSave {
    /// zombie.inventory.types.InventoryContainer.load after `super.load`: the inner container's id, the weight
    /// reduction, then `ItemContainer.load` into a cleared container.
    pub fn load(
        b: &mut ByteBuffer,
        world_version: i32,
        factory: &dyn ItemFactory,
    ) -> Result<Self, String> {
        let con = b.get_int()?;
        let weight_reduction = b.get_int()?.clamp(0, 100);
        let mut container = ItemContainer {
            id: con,
            ..ItemContainer::default()
        };
        container.load(b, world_version, factory)?;
        Ok(InventoryContainerSave {
            weight_reduction,
            container,
        })
    }
}

/// zombie.inventory.types.Radio, the part after Moveable.load: the device state where saved.
#[derive(Clone, Debug, PartialEq)]
pub struct RadioSave {
    pub device_data: Option<DeviceData>,
}

impl RadioSave {
    /// zombie.inventory.types.Radio.save after `super.save` (Moveable.save)
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put(i8::from(self.device_data.is_some()));
        if let Some(d) = &self.device_data {
            d.save(w);
        }
    }

    /// zombie.inventory.types.Radio.load after `super.load` (Moveable.load).
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let device_data = if b.get()? != 0 {
            Some(DeviceData::load(b)?)
        } else {
            None
        };
        Ok(RadioSave { device_data })
    }
}

/// zombie.inventory.types.MapItem, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct MapItemSave {
    pub map_id: String,
    pub symbols: SavedSymbols,
}

impl MapItemSave {
    /// zombie.inventory.types.MapItem.save after `super.save`: saveData
    pub fn save(&self, w: &mut ByteBufferWriter) {
        write_string(w, Some(&self.map_id));
        self.symbols.save(w);
    }

    /// zombie.inventory.types.MapItem.load after `super.load`.
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        Ok(MapItemSave {
            map_id: read_string(b)?,
            symbols: SavedSymbols::load(b)?,
        })
    }
}
