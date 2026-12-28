//! What item and container operations read from the rest of the game, and the arenas that hold them.
use std::collections::HashMap;

use std::path::Path;

use super::container::Container;
use super::fluid::FluidContainer;
use super::item::{ItemId, Kind, LiveItem, ToolHead};
use super::visual::Visual;
use crate::java::Random;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::clothing_decals::ClothingDecals;
use crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem;
use crate::zombie::core::skinnedmodel::population::outfit_manager::OutfitManager;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::file_guid_table::FileGuidTable;
use crate::zombie::game_time::GameTime;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::{
    script_actual_weight, script_complex, script_float, script_item_type, script_str, unported,
};
use crate::zombie::sandbox_options::SandboxOptions;
use crate::zombie::scripting::item::{Item, Value};
use crate::zombie::scripting::script_manager::{BucketIndex, ScriptManager};
use crate::zombie::util::pz_xml_util::parse_xml;

/// Implicit Attributes script for the two stock origin-bearing key types.
pub fn key_origin_attributes(script: &Item) -> Result<Option<Vec<(u8, i32)>>, String> {
    if !script.has_components() {
        return Ok(None);
    }
    if !matches!(script.full_name().as_str(), "Base.Key1" | "Base.CarKey")
        || !script.components.is_empty()
    {
        return Err(unported(format!("key components ({})", script.full_name())));
    }
    let mut values = Vec::new();
    for (key, value) in script.attribute_params() {
        let id = match key {
            "originx" => 5,
            "originy" => 6,
            "originz" => 7,
            _ => return Err(unported(format!("key attribute {key}"))),
        };
        let n = crate::java::parse_int(crate::java::trim(value)).unwrap_or(0);
        if let Some(entry) = values
            .iter_mut()
            .find(|entry: &&mut (u8, i32)| entry.0 == id)
        {
            entry.1 = n;
        } else {
            values.push((id, n));
        }
    }
    if values.len() != 3 {
        return Err(unported("incomplete key origin script"));
    }
    // AttributesScript.createTemplateContainer iterates its Java HashMap.
    // The stock generated key scripts spell the Z member "originZ".
    let names: Vec<_> = values
        .iter()
        .map(|(id, _)| match id {
            5 => "OriginX",
            6 => "OriginY",
            _ => "originZ",
        })
        .collect();
    let order = crate::java::hash_map_order(&names);
    Ok(Some(order.into_iter().map(|i| values[i]).collect()))
}

/// The three stock cutting weapons have only an implicit, fresh Sharpness
/// attribute. Combat and the native codec retain its live value separately
/// from the script template.
pub(crate) fn fresh_cutting_attributes(script: &Item) -> Result<bool, String> {
    if !matches!(
        script.full_name().as_str(),
        "Base.HuntingKnife" | "Base.Machete" | "Base.MeatCleaver"
    ) {
        return Ok(false);
    }
    if !script.components.is_empty()
        || script.attribute_params().collect::<Vec<_>>() != vec![("sharpness", "1.0")]
    {
        return Err(unported(format!(
            "cutting weapon attributes ({})",
            script.full_name()
        )));
    }
    Ok(true)
}

/// The only component-bearing weapon admitted here is the original Hammer
/// with implicit HeadCondition attributes. Explicit component blocks and
/// unrelated attributes still require their own runtime implementation.
fn window_tool_head(script: &Item) -> Result<Option<ToolHead>, String> {
    if !script.has_components() {
        return Ok(None);
    }
    if script.full_name() != "Base.Hammer" || !script.components.is_empty() {
        return Err(unported(format!(
            "window tool components ({})",
            script.full_name()
        )));
    }
    let mut condition = None;
    let mut max = None;
    let mut times_repaired = 0;
    for (key, value) in script.attribute_params() {
        let n = crate::java::parse_int(crate::java::trim(value))
            .unwrap_or(if key == "timesheadrepaired" { 0 } else { 10 })
            .clamp(0, 1000);
        match key {
            "headcondition" => {
                condition = Some(n);
                times_repaired = 0;
            }
            "headconditionmax" => max = Some(n),
            "timesheadrepaired" => times_repaired = n,
            _ => return Err(unported(format!("window tool attribute {key}"))),
        }
    }
    let condition = condition.ok_or_else(|| unported("hammer without HeadCondition"))?;
    let max = max.unwrap_or_else(|| {
        crate::zombie::inventory::item_picker_roll::script_int(script, "conditionMax")
    });
    Ok(Some(ToolHead {
        condition,
        max,
        times_repaired,
    }))
}

/// `ScriptManager.instance`'s items with the lookups `ScriptManager.FindItem`/`getItem` use.
pub struct Scripts<'a> {
    pub manager: &'a ScriptManager,
    index: BucketIndex,
    by_full: HashMap<String, usize>,
    /// `WorldDictionary.getItemRegistryID` of every item script of a new world: `DictionaryData.parseInfoLoadList`
    /// numbers the items from 0 in the iteration order of `itemLoadListMain`, a `HashMap<String, ItemInfo>` that
    /// `InitLoadPP` filled in the order the scripts were first met (`ScriptManager.item_parse_order`). `InitLoadPP`
    /// runs before the script is loaded, so `obsolete` is not known then: no vanilla script has `Obsolete` (UNKNOWN
    /// for a script that has).
    registry: HashMap<String, i16>,
    /// `WorldDictionary.getItemTypeFromID`
    registry_types: HashMap<i16, String>,
    /// the loaded world's dictionary, read in place of `registry` and `registry_types` (`from_lookups`)
    dictionary: Option<&'a crate::zombie::world::dictionary_data::DictionaryData>,
    /// `Item.getClothingItemAsset()` of every item script (by index), as `OutfitManager.loadAllClothingItems` sets it:
    /// the clothing item the script's `ClothingItem` names, `None` where it names none or the file guid table has no
    /// such file. An asset whose file did not parse is there too, not ready (`ClothingItem::failed`).
    pub clothing: Vec<Option<ClothingItem>>,
    /// `ClothingDecals.instance` (`None`: the original's null)
    pub decals: Option<ClothingDecals>,
    /// `ZomboidRadio.GetChannelList` (None: no radio can be made)
    pub radio_channels: Option<&'a crate::zombie::radio::zomboid_radio::ChannelNames>,
    /// `IsoSpriteManager.instance` + `TilePropertyAliasMap` (loaded in `new_with_clothing` for `Moveable.ReadFromWorldSprite`).
    pub sprites: Option<(
        crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
        crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    )>,
}

/// The name lookups of a `Scripts`: kept between items (making them reads every item script).
pub struct ScriptLookups {
    index: BucketIndex,
    by_full: HashMap<String, usize>,
}

impl ScriptLookups {
    pub fn new(manager: &ScriptManager) -> Self {
        ScriptLookups {
            index: manager.item_index(),
            by_full: (manager.items.iter().enumerate())
                .map(|(i, item)| (item.full_name(), i))
                .collect(),
        }
    }
}

impl<'a> Scripts<'a> {
    /// `from_dictionary` over kept lookups.
    pub fn from_lookups(
        manager: &'a ScriptManager,
        lookups: ScriptLookups,
        dictionary: &'a crate::zombie::world::dictionary_data::DictionaryData,
    ) -> Self {
        Scripts {
            manager,
            index: lookups.index,
            by_full: lookups.by_full,
            registry: HashMap::new(),
            registry_types: HashMap::new(),
            dictionary: Some(dictionary),
            clothing: Vec::new(),
            decals: None,
            radio_channels: None,
            sprites: None,
        }
    }

    pub fn into_lookups(self) -> ScriptLookups {
        ScriptLookups {
            index: self.index,
            by_full: self.by_full,
        }
    }

    /// The scripts of `manager` with the lookups of `ScriptManager`, the world dictionary's registry ids and the clothing
    /// assets `OutfitManager.loadAllClothingItems` attaches to them (read from the game folder `root`).
    pub fn new_with_clothing(manager: &'a ScriptManager, root: &Path) -> Result<Self, String> {
        let table = FileGuidTable::of_game_and_mods(root)?;
        let mut outfits = OutfitManager::init(root)?
            .ok_or_else(|| "media/clothing/clothing.xml is missing".to_string())?;
        // OutfitManager.loadAllClothingItems: the `replacePrimaryHand` and `replaceSecondHand` replacements keep their own
        // assets (not modelled: an alternate model name of an item is never set here)
        let clothing = manager
            .items
            .iter()
            .map(|item| {
                let name = script_str(item, "clothingItem").filter(|n| {
                    !crate::zombie::util::string_utils::is_null_or_whitespace(Some(n))
                })?;
                let guid = table
                    .get_guid_from_file_path(&format!("media/clothing/clothingItems/{name}.xml"))?
                    .to_string();
                outfits.get_clothing_item(&guid, &table, root).cloned()
            })
            .collect();
        let mut s = Self::without_clothing(manager);
        s.clothing = clothing;
        s.decals = ClothingDecals::init(root);
        s.sprites = crate::zombie::iso::iso_world::IsoWorld::load_tile_sprites(root, manager).ok();
        Ok(s)
    }

    /// Script dictionary without eager visual assets; the stock accessory factory resolves its own verified XML.
    pub fn new(manager: &'a ScriptManager) -> Self {
        Self::without_clothing(manager)
    }

    fn without_clothing(manager: &'a ScriptManager) -> Self {
        let keys: Vec<&str> = manager
            .item_parse_order
            .iter()
            .map(String::as_str)
            .collect();
        let mut registry = HashMap::new();
        let mut registry_types = HashMap::new();
        for (next, i) in crate::java::hash_map_order(&keys).into_iter().enumerate() {
            registry.insert(keys[i].to_string(), next as i16);
            registry_types.insert(next as i16, keys[i].to_string());
        }
        let ScriptLookups { index, by_full } = ScriptLookups::new(manager);
        Scripts {
            manager,
            index,
            by_full,
            registry,
            registry_types,
            dictionary: None,
            clothing: Vec::new(),
            decals: None,
            radio_channels: None,
            sprites: None,
        }
    }

    /// zombie.world.WorldDictionary.getItemRegistryID/getItemTypeFromID: use
    /// the loaded world's IDs rather than renumbering the scripts as a new world.
    pub fn from_dictionary(
        manager: &'a ScriptManager,
        dictionary: &crate::zombie::world::dictionary_data::DictionaryData,
    ) -> Self {
        let mut scripts = Self::without_clothing(manager);
        scripts.use_dictionary(dictionary);
        scripts
    }

    /// zombie.world.WorldDictionary.init: retain the IDs already stored in the save.
    pub fn use_dictionary(
        &mut self,
        dictionary: &crate::zombie::world::dictionary_data::DictionaryData,
    ) {
        self.registry = dictionary.item_types.clone();
        self.registry_types = dictionary
            .items
            .iter()
            .map(|(&id, info)| (id, info.full_type.clone()))
            .collect();
    }

    /// `Item.getClothingItemAsset()` of the script at `index` when the asset is ready (`ClothingItem.isReady()`).
    pub fn clothing_item(&self, index: usize) -> Option<&ClothingItem> {
        self.clothing
            .get(index)
            .and_then(Option::as_ref)
            .filter(|c| !c.failed)
    }

    /// `WorldDictionary.getItemTypeFromID` (the full type), `None` for the original's null.
    pub fn registry_type(&self, id: i16) -> Option<&str> {
        match self.dictionary {
            Some(d) => d.items.get(&id).map(|info| info.full_type.as_str()),
            None => self.registry_types.get(&id).map(String::as_str),
        }
    }

    /// `WorldDictionary.getItemRegistryID(fullType)` for a new world, -1 where the original gives it (not registered).
    pub fn registry_id(&self, full_type: &str) -> i16 {
        let registry = self.dictionary.map_or(&self.registry, |d| &d.item_types);
        registry.get(full_type).copied().unwrap_or(-1)
    }

    /// ScriptManager.FindItem(name): the index of the item script, `None` for the original's null.
    pub fn find_item(&self, name: &str) -> Option<usize> {
        let full = self.manager.find_item(&self.index, name)?;
        self.by_full.get(&full).copied()
    }

    pub fn item(&self, index: usize) -> &'a Item {
        &self.manager.items[index]
    }

    /// `Item.obsolete`
    pub fn is_obsolete(&self, index: usize) -> bool {
        matches!(self.item(index).get("obsolete"), Some(Value::Bool(true)))
    }
}

/// The items and containers of a scenario and everything outside them that their operations read.
/// The native function of a script's `OnCreate`: the new item and `Rand`.
pub type OnCreate<'f> =
    dyn FnMut(&mut LiveItem, &mut RandAbstract<Random>) -> Result<(), String> + 'f;

pub struct World<'a> {
    pub scripts: &'a Scripts<'a>,
    /// `Rand` (`RandStandard.INSTANCE`): a seeded `java.util.Random` here.
    pub rand: RandAbstract<Random>,
    /// The items are for the Lua session: every component is made and kept as saved bytes, and InventoryItem's
    /// `initialiseItem` and the id are the caller's to do.
    pub session: bool,
    pub game_time: GameTime,
    pub sandbox: SandboxOptions,
    /// `OutfitRNG` of the thread the items are made on
    pub outfit_rng: OutfitRng,
    /// `Core.getInstance().getPoisonousBerry()`: the berry (a full type) of this world that carries poison (drawn by
    /// `Core.initPoisonousBerry` when a world is made, stored in the save's `GameTime`); `None` when none is set.
    pub poisonous_berry: Option<String>,
    /// `Core.getInstance().getPoisonousMushroom()`, as the berry
    pub poisonous_mushroom: Option<String>,
    /// `(float)ZomboidGlobals.equippedOrWornEncumbranceMultiplier`
    pub equipped_multiplier: f32,
    pub items: Vec<LiveItem>,
    pub containers: Vec<Container>,
    /// `IsoWorld.instance.currentCell.processItems`
    pub process_items: Vec<ItemId>,
    /// `IsoWorld.instance.currentCell.processItemsRemove`
    pub process_items_remove: Vec<ItemId>,
}

impl<'a> World<'a> {
    pub fn new(
        scripts: &'a Scripts<'a>,
        sandbox: SandboxOptions,
        equipped_multiplier: f64,
        seed: i64,
    ) -> Self {
        World {
            scripts,
            rand: RandAbstract::new(Random::new(seed)),
            session: false,
            game_time: GameTime::default(),
            sandbox,
            // InventoryProbe.reset: the OutfitRNG of the thread starts from the seed 0 (a game's depends on what
            // the thread dressed before: UNKNOWN)
            outfit_rng: {
                let mut r = OutfitRng::default();
                r.set_seed(0);
                r
            },
            poisonous_berry: None,
            poisonous_mushroom: None,
            equipped_multiplier: equipped_multiplier as f32,
            items: Vec::new(),
            containers: Vec::new(),
            process_items: Vec::new(),
            process_items_remove: Vec::new(),
        }
    }

    /// The item class a script makes (`Item.itemType`): `Normal` unless the script names another.
    pub fn script_class(&self, script: usize) -> Result<ItemType, String> {
        script_item_type(self.scripts.item(script))
    }

    /// zombie.inventory.InventoryItemFactory.CreateItem(itemType): `InstanceItem`, then the factory's own steps (the
    /// random id; a drainable starts full). `Ok(None)` is the original's null (no such script). A script that
    /// `InstanceItem` would give a class, component, `OnCreate` or ammo type this port does not model is an `Err`.
    pub fn create_item(&mut self, item_type: &str) -> Result<Option<ItemId>, String> {
        self.create_item_inner(item_type, false, None)
    }

    /// `create_item` for a script with an `OnCreate`: `on_create` is the function the original's `initialiseItem` calls
    /// (a native `ItemCodeOnCreate` one), run on the item with the world's `Rand` before the factory draws the item id.
    pub fn create_item_with_on_create(
        &mut self,
        item_type: &str,
        on_create: &mut OnCreate<'_>,
    ) -> Result<Option<ItemId>, String> {
        self.create_item_inner(item_type, false, Some(on_create))
    }

    /// Used by `InventoryItem.loadItem`: in original Java, deserializing a saved item
    /// constructs the item instance without invoking `OnCreate` Lua callbacks (those only
    /// run in `InventoryItemFactory.CreateItem`).
    pub fn create_item_for_load(&mut self, item_type: &str) -> Result<Option<ItemId>, String> {
        self.create_item_inner(item_type, true, None)
    }

    /// `InventoryItem.registryId` of every item by these scripts' dictionary: items made before the save's was known.
    pub fn use_registry_ids(&mut self) {
        for item in &mut self.items {
            item.registry_id = self.scripts.registry_id(&item.full_type);
        }
    }

    fn create_item_inner(
        &mut self,
        item_type: &str,
        allow_on_create: bool,
        on_create: Option<&mut OnCreate<'_>>,
    ) -> Result<Option<ItemId>, String> {
        let mut empty_fluid = false;
        let si = if let Some(si) = self.scripts.find_item(item_type) {
            si
        } else {
            // createItemInternal: a type ending in "Empty" is looked up again without it; the script found that way is
            // used only when it has a fluid container or a durability component (not modelled), else the result is null
            if let Some(stripped) = item_type.strip_suffix("Empty") {
                if let Some(s2) = self.scripts.find_item(stripped) {
                    let script = self.scripts.item(s2);
                    if self.session && script.contains_component("Durability") {
                        s2
                    } else if self.session && script.contains_component("FluidContainer") {
                        empty_fluid = true;
                        s2
                    } else if self.session {
                        return Ok(None);
                    } else if script.has_components() {
                        FluidContainer::validate_script(script)?;
                        empty_fluid = true;
                        s2
                    } else {
                        return Ok(None);
                    }
                } else {
                    return Ok(None);
                }
            } else {
                return Ok(None);
            }
        };
        let script = self.scripts.item(si);
        let class = self.script_class(si)?;
        let session = self.session && class != ItemType::Key;
        let fresh_blade =
            !session && class == ItemType::Weapon && fresh_cutting_attributes(script)?;
        let tool_head = if !session
            && class == ItemType::Weapon
            && !fresh_blade
            && super::item::is_window_tool(&script.full_name())
        {
            window_tool_head(script)?
        } else {
            None
        };
        let key_origin = if class == ItemType::Key {
            key_origin_attributes(script)?
        } else {
            None
        };
        let fluid = if !session
            && script.has_components()
            && !fresh_blade
            && tool_head.is_none()
            && key_origin.is_none()
        {
            if class != ItemType::Normal {
                return Err(unported(format!(
                    "fluid component class ({})",
                    script.full_name()
                )));
            }
            Some(FluidContainer::validate_script(script)?)
        } else {
            None
        };
        if !self.session
            && !allow_on_create
            && on_create.is_none()
            && script_str(script, "luaCreate").is_some()
        {
            return Err(unported(format!("OnCreate ({})", script.full_name())));
        }
        if let Some(accept) = script_str(script, "acceptItemFunction")
            .map(crate::java::trim)
            .filter(|name| !name.is_empty())
        {
            // The installed KeyRing scripts use the original Lua callback;
            // `ItemContainer.is_item_allowed` ports its exact Key/FitsKeyRing predicate.
            // Unrelated Lua acceptance callbacks remain unsupported, not silently ignored.
            if self.session {
                // asked when an item goes in (`ItemContainer.isItemAllowed`)
            } else if !super::item::is_key_ring_script(script)
                || accept != "AcceptItemFunction.KeyRing"
            {
                return Err(unported(format!(
                    "AcceptItemFunction ({})",
                    script.full_name()
                )));
            }
        }
        let clothing_asset =
            if class == ItemType::Clothing && super::item::is_clean_clothing(&script.full_name()) {
                Some(self.clean_clothing_asset(script)?)
            } else {
                None
            };
        let mut item = LiveItem::instance_with_rng(
            si,
            script,
            class,
            Some(self.scripts),
            &mut self.rand,
            self.game_time.get_world_age_hours() as f32,
        )?;
        if item.firearm.is_some() {
            crate::zombie::characters::player_firearm::validate_family(self, &item)?;
        }
        if super::item::is_detachable_magazine(&item.full_type) {
            crate::zombie::characters::player_firearm::validate_magazine(self, &item)?;
        }
        if matches!(item.kind, Kind::KeyRing { .. } | Kind::Bag { .. }) {
            let (_, capacity) =
                crate::zombie::inventory::item_picker_roll::script_weight_capacity(script);
            let c = self.new_container(&script.name, capacity);
            if let Some(cat) = script_str(script, "onlyAcceptCategory") {
                self.set_only_accept_category(c, cat);
            }
            match &mut item.kind {
                Kind::KeyRing { container, .. } | Kind::Bag { container, .. } => {
                    *container = Some(c)
                }
                _ => {}
            }
        }
        if let Kind::Clothing(data) = &mut item.kind {
            // Clothing constructor: these three Rand draws occur even though
            // synchWithVisual replaces the constructor's random color.
            data.last_wetness_update = self.game_time.get_world_age_hours() as f32;
            data.asset = clothing_asset.ok_or("missing clothing asset")?;
        }
        // AttributeContainer.readFromScript copies the template before OutfitRNG.
        item.tool_head = tool_head;
        item.sharpness = fresh_blade.then_some(1.0);
        if fresh_blade {
            item.weapon_attribute_order = vec![0];
            item.weapon_script_info = true;
        } else if item.tool_head.is_some() {
            // Item.DoParam inserts TimesHeadRepaired when HeadCondition is parsed;
            // AttributesScript iterates the Java HashMap of named attributes.
            let mut names = Vec::new();
            let mut ids = Vec::new();
            for (key, _) in script.attribute_params() {
                match key {
                    "headcondition" => {
                        names.extend(["HeadCondition", "TimesHeadRepaired"]);
                        ids.extend([1u8, 4u8]);
                    }
                    "headconditionmax" => {
                        names.push("HeadConditionMax");
                        ids.push(2u8);
                    }
                    "timesheadrepaired" => {
                        names.push("TimesHeadRepaired");
                        ids.push(4u8);
                    }
                    _ => return Err(unported("Hammer attribute template member")),
                }
            }
            item.weapon_attribute_order = crate::java::hash_map_order(&names)
                .into_iter()
                .map(|i| ids[i])
                .collect();
            item.weapon_script_info = true;
        }
        item.key_script_info = key_origin.as_ref().map(|_| script.full_name());
        item.key_origin = key_origin;
        // GameEntityFactory.CreateInventoryItemEntity precedes OutfitRNG.
        if let Some(fluid) = fluid {
            item.fluid = Some(FluidContainer::from_script(fluid, &mut self.rand));
        }
        if session && script.has_components() {
            item.components = super::components::create(script, empty_fluid, &mut self.rand)?;
        }
        // InstanceItem: `OutfitRNG.setSeed(Rand.Next(Integer.MAX_VALUE))`, then `item.synchWithVisual()`
        let saved_seed = self.outfit_rng.get_seed();
        let outfit_seed = self.rand.next(i32::MAX);
        self.outfit_rng.set_seed(i64::from(outfit_seed));
        self.synch_with_visual(&mut item, script)?;
        self.outfit_rng.set_seed(saved_seed);
        if let Kind::Clothing(data) = &mut item.kind {
            // ItemVisual.pickUninitializedValues: hue, tint, base texture,
            // texture choice, decal in that order. The admitted assets
            // have fixed white tint, no random hue or decals.
            let mut outfit = OutfitRng::default();
            outfit.set_seed(i64::from(outfit_seed));
            data.visual.full_type = item.full_type.clone();
            data.visual.clothing_item_name = data
                .asset
                .mame
                .clone()
                .ok_or("missing clothing asset name")?;
            data.visual.hue = 0.0;
            data.visual.tint = Some([255; 3]);
            data.visual.base_texture = if data.asset.base_textures.is_empty() {
                -1
            } else {
                outfit.next(data.asset.base_textures.len() as i32)
            };
            data.visual.texture_choice = if data.asset.texture_choices.is_empty() {
                -1
            } else {
                outfit.next(data.asset.texture_choices.len() as i32)
            };
            item.col = [item.color_red, item.color_green, item.color_blue, 1.0];
        }
        // InstanceItem: `item.setRegistry_id(this)`, then `initialiseItem()` on the game's own threads (this one, as the
        // probe runs on the server's main thread): `setInitialised(true)`; the script's `OnCreate` is a Lua call, refused above
        item.registry_id = self.scripts.registry_id(&item.full_type);
        item.is_initialised = true;
        // `initialiseItem`: the script's OnCreate
        if let Some(on_create) = on_create {
            on_create(&mut item, &mut self.rand)?;
        }
        if empty_fluid {
            if let Some(fluid) = &mut item.fluid {
                fluid.empty();
            }
        }
        // the factory: `item.id = Rand.Next(2146250223) + 1233423`
        if !self.session {
            item.id = self.rand.next(2_146_250_223).wrapping_add(1_233_423);
        }
        // createItemInternal: `if (itemType.equals(Core.getInstance().getPoisonousBerry()))` the (Food) item gets detection
        // level 1 and power 5, the poisonous mushroom 2 and 10 (a ClassCastException when it is not a Food)
        for (named, level, power) in [
            (&self.poisonous_berry, 1, 5),
            (&self.poisonous_mushroom, 2, 10),
        ] {
            if named.as_deref()
                == Some(if empty_fluid {
                    item.full_type.as_str()
                } else {
                    item_type
                })
            {
                let Kind::Food(fd) = &mut item.kind else {
                    return Err("ClassCastException: not a Food".to_string());
                };
                fd.poison_detection_level = level;
                fd.poison_power = power;
            }
        }
        let id = self.items.len();
        self.items.push(item);
        if let Kind::KeyRing {
            container: Some(c), ..
        }
        | Kind::Bag {
            container: Some(c), ..
        } = self.items[id].kind
        {
            self.containers[c].containing_item = Some(id);
        }
        // `if (item instanceof Drainable) item.setCurrentUses((int)(item.getMaxUses() * useDelta))`, useDelta 1
        if matches!(
            self.items[id].kind,
            Kind::Drainable(_) | Kind::WeaponPart(_)
        ) {
            let uses = (self.items[id].max_uses() as f32 * 1.0f32) as i32;
            self.set_current_uses(id, uses);
        }
        Ok(Some(id))
    }

    /// Scope only the installed static clean glasses. Load the actual
    /// named asset, never invent a model, texture, or visual on failure.
    fn clean_clothing_asset(&self, script: &Item) -> Result<ClothingItem, String> {
        if !super::item::is_clean_clothing(&script.full_name())
            || script.has_components()
            || script_complex(script, "palettes").is_some()
            || script_complex(script, "bloodclothingtype").is_some()
        {
            return Err(unported(format!(
                "non-clean clothing factory ({})",
                script.full_name()
            )));
        }
        let name = script_str(script, "clothingItem").ok_or("missing ClothingItem script asset")?;
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Err(unported("non-ordinary clothing asset path"));
        }
        let root = self
            .scripts
            .manager
            .game_root
            .as_ref()
            .ok_or("not ported: clothing asset root unavailable")?;
        let path = root
            .join("media/clothing/clothingItems")
            .join(format!("{name}.xml"));
        let xml = parse_xml(&path)?;
        let mut asset = ClothingItem::from_xml(&xml)?;
        if !asset.is_static
            || !asset.has_model()
            || asset.allow_random_hue
            || asset.allow_random_tint
            || asset
                .decal_group
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            || !asset.masks.is_empty()
            || !asset.spawn_with.is_empty()
            || asset
                .attach_bone
                .as_deref()
                .is_none_or(|v| v.trim().is_empty())
            || (asset.base_textures.is_empty() && asset.texture_choices.is_empty())
        {
            return Err(unported(format!("non-clean clothing asset ({name})")));
        }
        asset.mame = Some(name.to_owned());
        Ok(asset)
    }

    /// ISMoveableSpriteProps.instanceItem for the validated ordinary glass
    /// sprites: Moveable.ReadFromWorldSprite gives it the sprite's PickUpWeight / 10, 0.1 for the four of them
    /// (measured in 42.23), as a custom weight. Caller must validate actual scene sprite properties.
    pub fn create_floor_glass_item(&mut self, variant: u8) -> Result<ItemId, String> {
        if variant > 3 {
            return Err("invalid original glass sprite variant".into());
        }
        let id = self
            .create_item("Base.BrokenGlass")?
            .ok_or("missing Base.BrokenGlass")?;
        let Kind::BrokenGlass(ref mut world_sprite) = self.items[id].kind else {
            return Err("Base.BrokenGlass is not the original Moveable".into());
        };
        *world_sprite = variant;
        let it = &mut self.items[id];
        it.weight = 1.0 / 10.0;
        it.actual_weight = 1.0 / 10.0;
        it.custom_weight = true;
        Ok(id)
    }

    /// InventoryItem.synchWithVisual for the classes modelled here (not a HandWeapon or Clothing): a fresh item whose
    /// script lists `StaticModelsByIndex` or `WorldStaticModelsByIndex` picks its model index (the larger of the two
    /// lists), and the icon of that index replaces its texture; a bag takes its colour from its visual. The texture is
    /// not modelled; a script whose `IconsForTexture` is too short for the index makes the original throw, which is an
    /// `Err` here.
    pub(super) fn synch_with_visual(
        &mut self,
        item: &mut LiveItem,
        script: &Item,
    ) -> Result<(), String> {
        let weapon_sprites = match &item.kind {
            Kind::HandWeapon(w) => w.weapon_sprites_by_index.as_ref().map(Vec::len),
            Kind::WindowTool => script_complex(script, "weaponspritesbyindex")
                .map(|v| crate::java::split_char(v, ';').len())
                .filter(|&n| n > 0),
            _ => None,
        };
        if let Some(max_index) = weapon_sprites.filter(|_| item.model_index == -1) {
            item.model_index = self.rand.next(max_index as i32);
        } else {
            let list = |key: &str| -> Option<usize> {
                let v = script_complex(script, key)?;
                let n = crate::java::split_char(v, ';').len();
                (n > 0).then_some(n)
            };
            let (a, b) = (
                list("staticmodelsbyindex"),
                list("worldstaticmodelsbyindex"),
            );
            if (a.is_some() || b.is_some()) && item.model_index == -1 {
                let max_index = match (a, b) {
                    (Some(a), Some(b)) => a.max(b),
                    (Some(a), None) => a,
                    (None, b) => b.unwrap_or(0),
                };
                item.model_index = self.rand.next(max_index as i32);
            }
        }
        if item.model_index != -1 {
            if let Some(icons) = script_complex(script, "iconsfortexture") {
                let n = crate::java::split_char(icons, ';').len();
                if n > 0 && item.model_index as usize >= n {
                    return Err(unported(format!(
                        "IndexOutOfBoundsException in synchWithVisual ({})",
                        script.full_name()
                    )));
                }
            }
        }
        // In Java both kinds are InventoryContainer. Even a key ring must
        // take this branch when its script provides a ready ClothingItem.
        if matches!(
            item.kind,
            Kind::Bag { .. }
                | Kind::KeyRing { .. }
                | Kind::GeneralClothing(_)
                | Kind::AlarmClockClothing(_, _)
        ) && self.get_visual(item)?
        {
            if let Kind::GeneralClothing(c) | Kind::AlarmClockClothing(c, _) = &mut item.kind {
                if c.blood_clothing_type.is_some() {
                    c.calc_total_blood_level(item.visual.as_ref())?;
                    c.calc_total_dirt_level(item.visual.as_ref())?;
                }
            }
            // `if (clothingItem.allowRandomTint && !this.customColor) setColor(new Color(visu.tint.r, g, b)) else
            // setColor(new Color(colorRed, colorGreen, colorBlue))`; the icon texture of a texture choice is not modelled
            let ci = self.scripts.clothing_item(item.script);
            let random_tint = ci.is_some_and(|c| c.allow_random_tint);
            if random_tint && !item.custom_color {
                let Some(tint) = item.visual.as_ref().and_then(|v| v.tint) else {
                    return Err("java.lang.NullPointerException: visu.tint".to_string());
                };
                item.col = [tint.r, tint.g, tint.b, 1.0];
            } else {
                item.col = [item.color_red, item.color_green, item.color_blue, 1.0];
            }
        }
        Ok(())
    }

    /// `SandboxOptions.instance.noBlackClothes.getValue()`
    fn no_black_clothes(&self) -> bool {
        matches!(
            self.sandbox.get("NoBlackClothes"),
            Some(crate::zombie::sandbox_options::Value::Boolean(true))
        )
    }

    /// InventoryItem.getVisual: whether the item has a visual. With a clothing asset that is ready (the script's: the
    /// alternate model name of an item is never set here) a missing visual is made and its uninitialized values picked
    /// (`OutfitRNG`), and the visual takes the asset's name and the item's alternate model name; with none the item's
    /// visual is dropped.
    pub(super) fn get_visual(&mut self, item: &mut LiveItem) -> Result<bool, String> {
        let scripts = self.scripts;
        let Some(ci) = scripts.clothing_item(item.script) else {
            item.visual = None;
            return Ok(false);
        };
        let mut v = match item.visual.take() {
            Some(v) => v,
            None => {
                let mut v = Visual {
                    full_type: item.full_type.clone(),
                    ..Visual::default()
                };
                let no_black = self.no_black_clothes();
                v.pick_uninitialized_values(
                    ci,
                    &mut self.outfit_rng,
                    scripts.decals.as_ref(),
                    no_black,
                )?;
                v
            }
        };
        v.clothing_item_name = ci.mame.clone().unwrap_or_default();
        v.alternate_model_name = String::new();
        item.visual = Some(v);
        Ok(true)
    }

    /// InventoryItem.setCurrentUses and the DrainableComboItem override (which updates the weight).
    pub fn set_current_uses(&mut self, id: ItemId, uses: i32) {
        self.items[id].uses = uses;
        if matches!(self.items[id].kind, Kind::Drainable(_)) {
            self.update_weight(id);
        }
    }

    /// zombie.inventory.InventoryItem.setKeyId and `Key.setKeyId`.
    pub fn set_key_id(&mut self, id: ItemId, key_id: i32) {
        match &mut self.items[id].kind {
            Kind::Key {
                key_id: current, ..
            } => {
                *current = if key_id == -1 {
                    self.rand.next(10_000_000)
                } else {
                    key_id
                }
            }
            _ => self.items[id].key_id = key_id,
        }
    }

    /// DrainableComboItem.updateWeight
    pub fn update_weight(&mut self, id: ItemId) {
        let script = self.scripts.item(self.items[id].script);
        let (replace, replace_full, weight_empty) = match &self.items[id].kind {
            Kind::Drainable(d) => (
                d.replace_on_deplete.is_some(),
                d.replace_on_deplete_full_type.clone(),
                d.weight_empty,
            ),
            _ => return,
        };
        let uses_float = self.items[id].current_uses_float();
        if replace {
            if uses_float >= 1.0f32 {
                self.items[id].custom_weight = true;
                self.items[id].set_actual_weight(script_actual_weight(script));
                let aw = self.actual_weight(id);
                self.items[id].set_weight(aw);
                return;
            }
            let empty = replace_full
                .as_deref()
                .and_then(|f| self.scripts.find_item(f));
            if let Some(e) = empty {
                let empty_aw = script_actual_weight(self.scripts.item(e));
                self.items[id].custom_weight = true;
                self.items[id].set_actual_weight(
                    (script_actual_weight(script) - empty_aw) * uses_float + empty_aw,
                );
                let aw = self.actual_weight(id);
                self.items[id].set_weight(aw);
            }
        }
        if weight_empty != 0.0 {
            self.items[id].custom_weight = true;
            self.items[id].set_actual_weight(
                (script_actual_weight(script) - weight_empty) * uses_float + weight_empty,
            );
        }
    }

    /// zombie.inventory.types.HandWeapon.attachWeaponPart(null, part, false)
    pub fn attach_weapon_part(&mut self, weapon_id: ItemId, part_id: ItemId) {
        let part_type = match &self.items[part_id].kind {
            Kind::WeaponPart(wp) => wp.part_type.clone(),
            _ => return,
        };
        let Some(pt) = part_type.filter(|s| !s.is_empty()) else {
            return;
        };
        let existing: Vec<ItemId> = match &self.items[weapon_id].kind {
            Kind::HandWeapon(hw) => hw.attachments.clone(),
            _ => return,
        };
        let mut next: Vec<ItemId> = existing
            .into_iter()
            .filter(|&pid| match &self.items[pid].kind {
                Kind::WeaponPart(wp) => wp.part_type.as_deref() != Some(pt.as_str()),
                _ => true,
            })
            .collect();
        next.push(part_id);
        if let Kind::HandWeapon(hw) = &mut self.items[weapon_id].kind {
            hw.attachments = next;
        }
    }

    /// InventoryItem.getActualWeightUnmodded, getActualWeight and the Food / HandWeapon overrides.
    pub fn actual_weight(&self, id: ItemId) -> f32 {
        let it = &self.items[id];
        if let Kind::HandWeapon(hw) = &it.kind {
            let mut weight = script_actual_weight(self.scripts.item(it.script));
            if !hw.attachments.is_empty() {
                let keys: Vec<&str> = hw
                    .attachments
                    .iter()
                    .map(|&pid| match &self.items[pid].kind {
                        Kind::WeaponPart(wp) => wp.part_type.as_deref().unwrap_or(""),
                        _ => "",
                    })
                    .collect();
                for i in crate::java::hash_map_order(&keys) {
                    if let Kind::WeaponPart(wp) = &self.items[hw.attachments[i]].kind {
                        weight += wp.weight_modifier;
                    }
                }
            }
            return weight;
        }
        let unmodded = || {
            if it.name == it.full_type {
                0.0f32
            } else {
                it.actual_weight.max(0.0f32)
            }
        };
        let Kind::Food(f) = &it.kind else {
            return unmodded();
        };
        let script = self.scripts.item(it.script);
        let used_delta = |this: &Self| {
            let _ = this;
            let mut used = 1.0f32;
            let hunger = script_float(script, "hungerChange");
            let thirst = script_float(script, "thirstChange");
            if hunger < 0.0 {
                used = f.hung_change * 100.0f32 / hunger;
            } else if thirst < 0.0 {
                used = self.food_thirst_change(id) * 100.0f32 / thirst;
            }
            used
        };
        if !it.extra_items.is_empty() {
            // haveExtraItems: the extra items' weights are not modelled
            return f32::NAN;
        }
        if it.replace_on_use.is_some() && !it.custom_weight {
            let empty = it
                .replace_on_use_full_type
                .as_deref()
                .and_then(|n| self.scripts.find_item(n));
            if let Some(e) = empty {
                let used = used_delta(self);
                let ew = script_actual_weight(self.scripts.item(e));
                return (script_actual_weight(script) - ew) * used + ew;
            }
        } else if !it.custom_weight {
            return script_actual_weight(script) * used_delta(self);
        }
        unmodded()
    }

    /// Food.getThirstChange
    pub fn food_thirst_change(&self, id: ItemId) -> f32 {
        let it = &self.items[id];
        let Kind::Food(f) = &it.kind else {
            return 0.0;
        };
        if it.burnt {
            f.thirst_change / 5.0f32
        } else if it.cooked {
            f.thirst_change / 2.0f32
        } else {
            f.thirst_change
        }
    }

    /// InventoryItem.getWeight and the Food / Clothing / HandWeapon overrides.
    pub fn weight(&self, id: ItemId) -> f32 {
        let it = &self.items[id];
        if matches!(it.kind, Kind::HandWeapon(_)) {
            return self.actual_weight(id);
        }
        if it.is_clothing() {
            let aw = self.actual_weight(id);
            if let Some(w) = it.clothing_weight(aw) {
                return w;
            }
        }
        if matches!(it.kind, Kind::Food(_)) && it.replace_on_use.is_some() {
            return self.actual_weight(id);
        }
        it.weight.max(0.0f32)
    }

    /// InventoryItem.getContentsWeight: the rounds it holds, or fluid amount.
    pub fn contents_weight(&self, id: ItemId) -> f32 {
        let it = &self.items[id];
        if let Kind::KeyRing {
            container: Some(c), ..
        }
        | Kind::Bag {
            container: Some(c), ..
        } = it.kind
        {
            return self.container_contents_weight(c);
        }
        if let Some(key) = &it.ammo_item {
            if let Some(si) = self.scripts.find_item(key) {
                let ammo_weight = script_actual_weight(self.scripts.item(si));
                let mut contents = 0.0;
                if let Some(gun) = &it.firearm {
                    if gun.have_chamber && gun.round_chambered {
                        contents += ammo_weight;
                    }
                    if gun.contains_clip {
                        if let Some(mag) = self.scripts.find_item(&gun.magazine_type) {
                            contents += script_actual_weight(self.scripts.item(mag));
                        }
                    }
                }
                if let (Kind::HandWeapon(gun), None) = (&it.kind, &it.firearm) {
                    if gun.have_chamber && gun.round_chambered {
                        contents += ammo_weight;
                    }
                    if gun.contains_clip {
                        if let Some(si) = gun
                            .magazine_type
                            .as_deref()
                            .and_then(|mag| self.scripts.find_item(mag))
                        {
                            contents += script_actual_weight(self.scripts.item(si));
                        }
                    }
                }
                return contents + ammo_weight * it.current_ammo_count as f32;
            }
        }
        if let Some(fluid) = &it.fluid {
            return fluid.amount();
        }
        0.0
    }

    /// InventoryItem.getUnequippedWeight
    pub fn unequipped_weight(&self, id: ItemId) -> f32 {
        self.actual_weight(id) + self.contents_weight(id)
    }

    /// InventoryItem.getEquippedWeight and the InventoryContainer override: the bag's own weight is cut by the
    /// multiplier, its contents by the weight reduction.
    pub fn equipped_weight(&self, id: ItemId) -> f32 {
        if let Kind::KeyRing {
            weight_reduction: reduction,
            ..
        }
        | Kind::Bag {
            weight_reduction: reduction,
            ..
        } = self.items[id].kind
        {
            let mut weight_reduction = 1.0f32;
            if reduction > 0 {
                weight_reduction = 1.0f32 - reduction as f32 / 100.0f32;
            }
            return self.actual_weight(id) * self.equipped_multiplier
                + self.contents_weight(id) * weight_reduction;
        }
        (self.actual_weight(id) + self.contents_weight(id)) * self.equipped_multiplier
    }
}

#[cfg(test)]
mod clothing_tests {
    use super::*;
    use crate::zombie::scripting::script_manager::ScriptModule;

    #[test]
    fn clothing_factory_requires_clean_asset_and_keeps_general_clothing_out_of_player() {
        let mut manager = ScriptManager::default();
        manager.module_list.push(ScriptModule {
            name: "Base".into(),
            ..Default::default()
        });
        for name in ["Glasses_Aviators", "UnimplementedShirt"] {
            let mut script = Item::new("Base", name);
            script
                .unported
                .push(("itemtype".into(), "base:clothing".into()));
            script
                .unported
                .push(("bodylocation".into(), "base:eyes".into()));
            script.set("clothingItem", Value::Str(Some(name.into())));
            manager.item_parse_order.push(script.full_name());
            manager.items.push(script);
        }
        let scripts = Scripts::new(&manager);
        let mut w = World::new(&scripts, SandboxOptions::default(), 0.3, 42);
        assert!(w.create_item("Base.Glasses_Aviators").is_err());
        assert!(w.items.is_empty());
        assert_eq!(w.rand.id(), 0);
        // E67 models generic Clothing in the inventory core. It is not a
        // clean accessory and must not enter the bounded player bridge.
        let shirt = w.create_item("Base.UnimplementedShirt").unwrap().unwrap();
        assert!(matches!(w.items[shirt].kind, Kind::GeneralClothing(_)));
        assert!(w.items[shirt].is_clothing());
        assert!(w.items[shirt].clothing().is_none());
        assert!(crate::zombie::characters::player_equipment::wearable_location(&w, shirt).is_err());
        let root = w.new_container("inventory", 50);
        let before = (w.items.len(), w.rand.id(), w.rand.rand.clone());
        assert!(
            crate::zombie::characters::player_inventory::add_clothing_item_type(
                &mut w,
                root,
                "Base.UnimplementedShirt"
            )
            .is_err()
        );
        assert_eq!((w.items.len(), w.rand.id(), w.rand.rand.clone()), before);
        assert!(w.containers[root].items.is_empty());
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts and clothing assets"]
    fn installed_clean_glasses_factory_has_real_visual_and_exact_constructor_draws() {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&root).unwrap();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::default(), 0.3, 42);
        let mut oracle_rand = RandAbstract::new(Random::new(42));
        for (name, texture, fall) in [
            ("Glasses_Aviators", "aviatorglasses", 50),
            ("Glasses", "reflectiveglasses", 20),
            ("Glasses_Sun", "aviatorglasses", 50),
        ] {
            let full_type = format!("Base.{name}");
            for _ in 0..3 {
                oracle_rand.next(255);
            }
            oracle_rand.next(i32::MAX);
            let java_id = oracle_rand.next(2_146_250_223).wrapping_add(1_233_423);
            let id = world.create_item(&full_type).unwrap().unwrap();
            let item = &world.items[id];
            assert_eq!(item.class_name(), "Clothing");
            assert_eq!(item.category(), "Clothing");
            assert_eq!(item.id, java_id);
            assert_eq!(world.rand.id(), oracle_rand.id());
            assert_eq!(item.condition, item.condition_max);
            assert_eq!(item.col, [1.0; 4]);
            let clothing = item.clothing().unwrap();
            assert_eq!(clothing.body_location.to_string(), "base:eyes");
            assert_eq!(clothing.chance_to_fall, fall);
            assert_eq!(clothing.wetness, 0.0);
            assert_eq!(clothing.blood_level, 0.0);
            assert_eq!(clothing.dirtiness, 0.0);
            assert_eq!(clothing.asset.attach_bone.as_deref(), Some("Bip01_Head"));
            assert_eq!(clothing.asset.texture_choices, [texture]);
            let visual = item.visual().unwrap();
            assert_eq!(visual.full_type, full_type);
            assert_eq!(visual.clothing_item_name, name);
            assert_eq!(visual.base_texture, -1);
            assert_eq!(visual.texture_choice, 0);
            assert_eq!(visual.tint, Some([255; 3]));
            assert_eq!(visual.hue, 0.0);
            assert!(visual.holes.is_none() && visual.blood.is_none() && visual.dirt.is_none());
            assert_eq!(world.actual_weight(id), 0.1);
            assert_eq!(world.weight(id), 0.1);
            assert_eq!(world.equipped_weight(id), 0.1_f32 * 0.3);
        }
        assert_eq!(world.rand.next(1000000), oracle_rand.next(1000000));
    }
}

#[cfg(test)]
mod window_tool_tests {
    use super::*;

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts"]
    fn real_window_material_factory() {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&root).unwrap();
        let scripts = Scripts::new(&manager);
        let mut world = World::new(&scripts, SandboxOptions::default(), 1.0, 1234);
        for (name, class, weight, condition, head, draws) in [
            (
                "Base.Hammer",
                ItemType::Weapon,
                1.5,
                10,
                Some(ToolHead {
                    condition: 10,
                    max: 10,
                    times_repaired: 0,
                }),
                3,
            ),
            ("Base.Crowbar", ItemType::Weapon, 2.0, 15, None, 3),
            ("Base.Plank", ItemType::Weapon, 3.0, 10, None, 2),
            ("Base.Nails", ItemType::Normal, 0.05, 10, None, 2),
            ("Base.Sheet", ItemType::Normal, 1.0, 10, None, 2),
            // no sprites here: Moveable's own 1.0
            ("Base.BrokenGlass", ItemType::Moveable, 1.0, 10, None, 2),
        ] {
            let before = world.rand.id();
            let id = world.create_item(name).unwrap().unwrap();
            let item = &world.items[id];
            assert_eq!(item.item_type, class, "{name}");
            assert_eq!(item.actual_weight, weight, "{name}");
            assert_eq!(item.condition, condition, "{name}");
            assert_eq!(item.tool_head, head, "{name}");
            assert_eq!(world.rand.id() - before, draws, "{name}");
        }
        let glass = world.create_floor_glass_item(3).unwrap();
        assert!(matches!(world.items[glass].kind, Kind::BrokenGlass(3)));
        assert_eq!(world.items[glass].actual_weight, 0.1);
        assert!(world.create_floor_glass_item(4).is_err());
    }

    #[test]
    fn unsupported_hammer_attributes_are_not_ignored() {
        let mut item = Item::new("Base", "Hammer");
        item.do_param("HeadCondition", "10").unwrap();
        assert!(window_tool_head(&item).unwrap().is_some());
        item.do_param("Sharpness", "1.0").unwrap();
        assert!(window_tool_head(&item).is_err());
    }
}
