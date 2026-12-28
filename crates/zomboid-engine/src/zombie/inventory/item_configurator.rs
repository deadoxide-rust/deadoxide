//! zombie.inventory.ItemConfigurator: the numbers the item configurations match on. Every name a spawned item can be
//! asked about (zones, rooms, containers, vehicles) and every tile gets one. `ItemConfig.BuildBuckets` and
//! `ConfigureItem` are NOT PORTED: no script of the installed game is an `itemConfig` (`has_item_configs` tells).
use std::collections::HashMap;

use crate::java;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::scripting::script_manager::ScriptManager;
use crate::zombie::util::string_utils::is_null_or_whitespace;

/// ItemConfigurator.vehicle_containers
const VEHICLE_CONTAINERS: [&str; 9] = [
    "TruckBed",
    "TruckBedOpen",
    "SeatFrontLeft",
    "SeatFrontRight",
    "SeatMiddleLeft",
    "SeatMiddleRight",
    "SeatRearLeft",
    "SeatRearRight",
    "GloveBox",
];

/// zombie.inventory.ItemConfigurator's statics.
#[derive(Clone, Debug, Default)]
pub struct ItemConfigurator {
    next_id: i32,
    string_integer_hash_map: HashMap<String, i32>,
    tile_integer_hash_map: HashMap<String, i32>,
}

impl ItemConfigurator {
    /// zombie.inventory.ItemConfigurator.registerString
    fn register_string(&mut self, s: Option<&str>) -> bool {
        match s {
            Some(s) if !self.string_integer_hash_map.contains_key(s) => {
                self.string_integer_hash_map
                    .insert(s.to_string(), self.next_id);
                self.next_id += 1;
                true
            }
            _ => false,
        }
    }

    /// zombie.inventory.ItemConfigurator.registerZone
    pub fn register_zone(&mut self, s: Option<&str>) -> bool {
        self.register_string(s)
    }

    /// zombie.inventory.ItemConfigurator.GetIdForString
    pub fn get_id_for_string(&self, s: &str) -> i32 {
        self.string_integer_hash_map.get(s).copied().unwrap_or(-1)
    }

    /// zombie.inventory.ItemConfigurator.GetIdForSprite
    pub fn get_id_for_sprite(&self, s: &str) -> i32 {
        self.tile_integer_hash_map.get(s).copied().unwrap_or(-1)
    }

    /// (name, id) of every registered string, by id
    pub fn strings(&self) -> Vec<(&str, i32)> {
        by_id(&self.string_integer_hash_map)
    }

    /// (name, id) of every tile, by id
    pub fn tiles(&self) -> Vec<(&str, i32)> {
        by_id(&self.tile_integer_hash_map)
    }

    /// zombie.inventory.ItemConfigurator.Preprocess: both maps emptied (`nextId` goes on counting), then every name in
    /// the original's order. `named_map` is a HashMap there: its buckets' order, the names of one bucket in the order
    /// their sprites were made.
    pub fn preprocess(
        &mut self,
        grid: &IsoMetaGrid,
        scripts: &ScriptManager,
        sprites: &IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) {
        self.string_integer_hash_map.clear();
        self.tile_integer_hash_map.clear();
        for zone in &grid.zones {
            for s in [zone.name.as_deref(), zone.type_.as_deref()] {
                if !is_null_or_whitespace(s) {
                    self.register_string(s);
                }
            }
        }
        for building in &grid.buildings {
            for room in &grid.building(*building).rooms {
                self.register_string(Some(&grid.room(*room).name));
            }
        }
        for item in scripts.all_items() {
            let item = &scripts.items[item];
            if is_container(item) {
                self.register_string(Some(&item.name));
            }
        }
        for name in VEHICLE_CONTAINERS {
            self.register_string(Some(name));
        }
        for vehicle in &scripts.vehicles {
            self.register_string(vehicle.name.as_deref());
        }
        self.register_string(Some("freezer"));

        let mut named: Vec<(&str, SpriteRef)> = sprites
            .named_map
            .iter()
            .map(|(name, sprite)| (name.as_str(), *sprite))
            .collect();
        named.sort_unstable_by_key(|(_, sprite)| sprite.0);
        let names: Vec<&str> = named.iter().map(|(name, _)| *name).collect();
        for i in java::hash_map_order(&names) {
            let properties = &sprites.sprite(named[i].1).properties;
            if properties.has(IsoFlagType::container) {
                self.register_string(properties.get(alias, "container"));
            }
        }
        for sprite in sprites.int_map.values() {
            let sprite = sprites.sprite(*sprite);
            if let (0.., Some(name)) = (sprite.id, &sprite.name) {
                self.tile_integer_hash_map.insert(name.clone(), sprite.id);
            }
        }
    }
}

/// Whether a mod's script gives `ScriptManager.getAllItemConfigs` something to build.
pub fn has_item_configs(scripts: &ScriptManager) -> bool {
    scripts.module_list.iter().any(|m| {
        m.names
            .iter()
            .any(|(tag, names)| tag.eq_ignore_ascii_case("itemConfig") && !names.is_empty())
    })
}

/// `item.isItemType(ItemType.CONTAINER)`
fn is_container(item: &crate::zombie::scripting::item::Item) -> bool {
    use crate::zombie::inventory::inventory_item::ItemType;
    crate::zombie::inventory::item_picker_roll::script_item_type(item) == Ok(ItemType::Container)
}

fn by_id(map: &HashMap<String, i32>) -> Vec<(&str, i32)> {
    let mut v: Vec<_> = map.iter().map(|(name, id)| (name.as_str(), *id)).collect();
    v.sort_unstable_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)));
    v
}
