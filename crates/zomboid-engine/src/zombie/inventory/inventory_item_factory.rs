//! zombie.inventory.InventoryItemFactory: creating an item from its WorldDictionary id and item script, as save
//! loading needs it (`CreateItem(short)`), with the recorded-media table items refer to.
use std::collections::{HashMap, HashSet};

use super::inventory_item::{ItemFactory, ItemTemplate, ItemType};
use super::item_picker_roll::MoveableSprite;
use crate::java;
use crate::zombie::game_window::ClientStartup;
use crate::zombie::radio::media::recorded_media::RecordedMedia;
use crate::zombie::scripting::item::Value;
use crate::zombie::scripting::script_manager::ScriptManager;
use crate::zombie::world::dictionary_data::DictionaryData;

/// zombie.inventory.InventoryItemFactory.getItem(itemType, true): the item script for `item_type`, or for the type
/// without a trailing `Empty` when that script has a Durability or FluidContainer component. The index of the item
/// in ScriptManager's items.
pub fn get_item(startup: &ClientStartup, item_type: &str) -> Option<usize> {
    let mut script_item = startup.find_item(item_type);
    if script_item.is_none() && item_type.ends_with("Empty") {
        let item_type = &item_type[..item_type.len() - 5];
        script_item = startup.find_item(item_type);
        if let Some(i) = script_item {
            let item = startup.item(i)?;
            if item.contains_component("Durability") {
                // DebugType.Entity.debugln("Durability Component: " + itemType)
            } else if !item.contains_component("FluidContainer") {
                script_item = None;
            }
        }
    }
    script_item
}

/// An item `create_item` made: its script (index in ScriptManager's items), full type and `id`.
#[derive(Clone, Debug, PartialEq)]
pub struct CreatedItem {
    pub script: usize,
    pub full_type: String,
    pub item_type: ItemType,
    pub id: i32,
}

/// zombie.inventory.InventoryItemFactory.CreateItem(String) in a client's startup (`createItemInternal(type, 1.0F,
/// true, true)`): the script (`get_item`; none: logged, null), `Item.InstanceItem(null, true)`, then `item.id =
/// Rand.Next(2146250223) + 1233423`. InstanceItem's only draw for these classes is `OutfitRNG.setSeed(Rand.Next(
/// Integer.MAX_VALUE))` around `synchWithVisual` (measured: BareHands and BaseballBat draw exactly these two), which
/// saves OutfitRNG's `getSeed()` before and `setSeed`s it again after: so OutfitRNG leaves every item creation
/// re-seeded from its own state (zero the first time), whatever synchWithVisual drew. Only
/// `Normal` and `Weapon` scripts without components or `OnCreate` are ported (the others' constructors, palettes,
/// fluid containers or Lua draw more), and `Moveables.*` types; the rest is an `Err`. `ItemConfigurator
/// .ConfigureItemOnCreate` is assumed to draw nothing (UNKNOWN beyond the two measured items); the poisonous berry
/// and mushroom checks compare with Core's null and change nothing; `initialiseItem` does not run (not the game
/// thread).
pub fn create_item<R: crate::java::JavaRandom>(
    startup: &ClientStartup,
    rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<R>,
    outfit_rng: &mut crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng,
    item_type: &str,
) -> Result<Option<CreatedItem>, String> {
    if item_type.starts_with("Moveables.") && !item_type.eq_ignore_ascii_case("Moveables.Moveable")
    {
        return Err(format!(
            "not ported: InventoryItemFactory.CreateItem of a moveable ({item_type})"
        ));
    }
    let Some(script) = get_item(startup, item_type) else {
        return Ok(None);
    };
    let item = startup.item(script).ok_or("no item script")?;
    let class = crate::zombie::inventory::item_picker_roll::script_item_type(item)?;
    if !matches!(class, ItemType::Normal | ItemType::Weapon)
        || item.has_components()
        || crate::zombie::inventory::item_picker_roll::script_str(item, "luaCreate").is_some()
    {
        return Err(format!(
            "not ported: InventoryItemFactory.CreateItem of {} ({class:?})",
            item.full_name()
        ));
    }
    let seed = outfit_rng.get_seed();
    outfit_rng.set_seed(i64::from(rand.next(i32::MAX)));
    // synchWithVisual: whatever it draws is undone by the restore
    outfit_rng.set_seed(seed);
    let id = rand.next(2_146_250_223).wrapping_add(1_233_423);
    Ok(Some(CreatedItem {
        script,
        full_type: item.full_name(),
        item_type: class,
        id,
    }))
}

/// What item creation reads from an item script.
#[derive(Clone, Debug, PartialEq)]
struct ScriptInfo {
    obsolete: bool,
    /// `None`: no base-game `ItemType` (Item.InstanceItem would create nothing).
    item_type: Option<ItemType>,
    condition_max: i32,
    hunger_change: f32,
    draws: CreateScript,
}

/// zombie.inventory.InventoryItemFactory over a save's dictionary and the loaded item scripts.
pub struct InventoryItemFactory<'a> {
    dictionary: &'a DictionaryData,
    scripts: HashMap<String, ScriptInfo>,
    recorded_media: RecordedMedia,
    /// Ids the Lua `OnInitRecordedMedia` handler registers (`RecMedia["<id>"]` keys of recorded_media.lua).
    media_ids: HashSet<String>,
    /// What the creation draws read from the running game (`set_flatpack_sprites`, `set_radio_channels`, ...).
    env: CreateEnv,
}

impl<'a> InventoryItemFactory<'a> {
    /// `recorded_media_lua` is media/lua/shared/RecordedMedia/recorded_media.lua; its `RecMedia["<id>"] = {` lines
    /// are the ids ISRecordedMedia.init registers (the Lua is not run).
    pub fn new(
        dictionary: &'a DictionaryData,
        scripts: &ScriptManager,
        recorded_media: RecordedMedia,
        recorded_media_lua: &str,
    ) -> Self {
        let scripts = scripts
            .items
            .iter()
            .map(|i| {
                let item_type = i
                    .unported
                    .iter()
                    .rev()
                    .find(|(k, _)| k == "itemtype")
                    .and_then(|(_, v)| ItemType::from_script(java::trim(v)));
                let condition_max = match i.get("conditionMax") {
                    Some(Value::I32(v)) => *v,
                    _ => 10,
                };
                let hunger_change = match i.get("hungerChange") {
                    Some(Value::F32(v)) => *v,
                    _ => 0.0,
                };
                (
                    i.full_name(),
                    ScriptInfo {
                        obsolete: matches!(i.get("obsolete"), Some(Value::Bool(true))),
                        item_type,
                        condition_max,
                        hunger_change,
                        draws: CreateScript::of(i),
                    },
                )
            })
            .collect();
        let media_ids = recorded_media_lua
            .lines()
            .filter_map(|l| {
                l.strip_prefix("RecMedia[\"")?
                    .split('"')
                    .next()
                    .map(str::to_string)
            })
            .collect();
        InventoryItemFactory {
            dictionary,
            scripts,
            recorded_media,
            media_ids,
            env: CreateEnv::default(),
        }
    }
}

/// All of an `InventoryItemFactory` but the dictionary: kept between chunk loads (making it reads every item script).
pub struct ItemFactoryTables {
    scripts: HashMap<String, ScriptInfo>,
    recorded_media: RecordedMedia,
    media_ids: HashSet<String>,
    env: CreateEnv,
}

impl<'a> InventoryItemFactory<'a> {
    pub fn from_tables(dictionary: &'a DictionaryData, t: ItemFactoryTables) -> Self {
        InventoryItemFactory {
            dictionary,
            scripts: t.scripts,
            recorded_media: t.recorded_media,
            media_ids: t.media_ids,
            env: t.env,
        }
    }

    pub fn into_tables(self) -> ItemFactoryTables {
        ItemFactoryTables {
            scripts: self.scripts,
            recorded_media: self.recorded_media,
            media_ids: self.media_ids,
            env: self.env,
        }
    }
}

impl ItemFactory for InventoryItemFactory<'_> {
    /// zombie.inventory.InventoryItemFactory.CreateItem (short): a valid dictionary entry whose script exists
    /// (`Moveables.*` types use the `Moveables.Moveable` script).
    fn create_item(&self, registry_id: i16) -> Option<ItemTemplate> {
        let info = self.dictionary.items.get(&registry_id)?;
        if info.obsolete || info.removed {
            return None;
        }
        let script = if info.full_type.starts_with("Moveables.") {
            "Moveables.Moveable"
        } else {
            info.full_type.as_str()
        };
        let si = self.scripts.get(script)?;
        let item_type = si.item_type?;
        Some(ItemTemplate {
            full_type: info.full_type.clone(),
            item_type,
            condition_max: si.condition_max,
            // Item.InstanceItem: food.setBaseHunger(this.hungerChange / 100.0F)
            base_hunger: if item_type == ItemType::Food {
                si.hunger_change / 100.0
            } else {
                0.0
            },
        })
    }

    fn create_item_drawing(
        &self,
        registry_id: i16,
        rand: &mut dyn ItemRand,
    ) -> Result<Option<ItemTemplate>, String> {
        self.create_draws(registry_id, rand)?;
        Ok(self.create_item(registry_id))
    }

    fn moveable_weight(&self, sprite: &str) -> Option<f32> {
        self.env.moveable_weights.get(sprite).copied()
    }

    fn is_obsolete(&self, full_type: &str) -> bool {
        self.scripts.get(full_type).is_some_and(|s| s.obsolete)
    }

    fn media_data_from_index(&self, index: i16) -> Option<String> {
        self.recorded_media
            .get_media_data_from_index(index, &|id| self.media_ids.contains(id))
            .map(str::to_string)
    }
}

/// The `Rand` an item creation draws from: the zombie.core.random.RandAbstract methods it calls, object safe so that
/// `ItemFactory` can take it.
pub trait ItemRand {
    /// zombie.core.random.RandAbstract.Next (int max)
    fn next(&mut self, max: i32) -> i32;
    /// zombie.core.random.RandAbstract.Next (int min, int max)
    fn next_range(&mut self, min: i32, max: i32) -> i32;
    /// zombie.core.random.RandAbstract.Next (float min, float max)
    fn next_float(&mut self, min: f32, max: f32) -> f32;
}

impl<R: crate::java::JavaRandom> ItemRand
    for crate::zombie::core::random::rand_abstract::RandAbstract<R>
{
    fn next(&mut self, max: i32) -> i32 {
        crate::zombie::core::random::rand_abstract::RandAbstract::next(self, max)
    }
    fn next_range(&mut self, min: i32, max: i32) -> i32 {
        crate::zombie::core::random::rand_abstract::RandAbstract::next_range(self, min, max)
    }
    fn next_float(&mut self, min: f32, max: f32) -> f32 {
        crate::zombie::core::random::rand_abstract::RandAbstract::next_float(self, min, max)
    }
}

/// The `DeviceData` settings of a `Radio` script that decide its creation draws.
#[derive(Clone, Debug, PartialEq)]
struct RadioScript {
    television: bool,
    two_way: bool,
    high_tier: bool,
    /// `setMinChannelRange(minChannel)` / `setMaxChannelRange(maxChannel)`: outside 200..=1000000 the bound itself.
    min: i32,
    max: i32,
}

/// What the `Rand` draws of `Item.InstanceItem` read from an item script.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CreateScript {
    /// `paletteChoices`: the `Palettes` value split at '/', trimmed.
    palettes: Vec<String>,
    /// `padlock` (a Key).
    padlock: bool,
    world_object_sprite: Option<String>,
    radio: RadioScript,
    map: Option<String>,
    /// `hasComponents()`: GameEntityFactory.CreateInventoryItemEntity makes the item's components.
    has_components: bool,
    fluid_blocks: usize,
    fluid: Option<crate::zombie::scripting::item::FluidScript>,
    /// The lengths of `WeaponSpritesByIndex`, `StaticModelsByIndex`, `WorldStaticModelsByIndex` (`None`: absent).
    weapon_sprites: Option<i32>,
    static_models: Option<i32>,
    world_static_models: Option<i32>,
    /// `ItemConfig`: ItemConfigurator.ConfigureItemOnCreate would run the item config's randomizers (NOT PORTED).
    item_config: bool,
}

impl CreateScript {
    pub(crate) fn of(i: &crate::zombie::scripting::item::Item) -> Self {
        use crate::zombie::inventory::item_picker_roll::{
            script_bool, script_complex, script_int, script_str,
        };
        let list_len =
            |key: &str| script_complex(i, key).map(|v| java::split_char(v, ';').len() as i32);
        let bound = |v: i32, fallback: i32| {
            if (200..=1_000_000).contains(&v) {
                v
            } else {
                fallback
            }
        };
        CreateScript {
            palettes: script_complex(i, "palettes")
                .map(|v| {
                    java::split_char(v, '/')
                        .into_iter()
                        .map(|p| java::trim(p).to_string())
                        .collect()
                })
                .unwrap_or_default(),
            padlock: script_bool(i, "padlock"),
            world_object_sprite: script_str(i, "worldObjectSprite").map(str::to_string),
            radio: RadioScript {
                television: script_bool(i, "isTelevision"),
                two_way: script_bool(i, "twoWay"),
                high_tier: script_bool(i, "isHighTier"),
                min: bound(script_int(i, "minChannel"), 200),
                max: bound(script_int(i, "maxChannel"), 1_000_000),
            },
            map: script_str(i, "map").map(str::to_string),
            has_components: i.has_components(),
            fluid_blocks: i.fluid_blocks,
            fluid: i.fluid.clone(),
            weapon_sprites: list_len("weaponspritesbyindex"),
            static_models: list_len("staticmodelsbyindex"),
            world_static_models: list_len("worldstaticmodelsbyindex"),
            item_config: script_str(i, "itemConfigKey").is_some(),
        }
    }
}

/// What the creation draws read from the running game, outside the item scripts.
#[derive(Clone, Debug, Default)]
pub(crate) struct CreateEnv {
    /// The sprites whose `Moveable.ReadFromWorldSprite` draws a flatpack colour: in `IsoSpriteManager.namedMap`,
    /// `IsMoveAble`, no `CustomItem`, part of a sprite grid. Empty: no sprite draws (the item_picker_roll headless case).
    pub(crate) flatpack_sprites: HashSet<String>,
    /// The weight `ReadFromWorldSprite` gives an item of each `IsMoveAble` sprite.
    pub(crate) moveable_weights: HashMap<String, f32>,
    /// `ZomboidRadio.GetChannelList(category)`: the frequencies of each category (their order only picks the preset a
    /// radio tunes to, which is not modelled). Empty: no category is registered (no preset draw).
    pub(crate) radio_channels: HashMap<String, Vec<i32>>,
    /// `MapDefinitions.definitions` (the `LootMaps.Init` keys of the Lua): 0 is "Default" without a draw.
    pub(crate) map_definitions: i32,
    /// `Core.lastStand`
    pub(crate) last_stand: bool,
}

/// What an item creation drew that is visible on the item (for the oracle).
#[derive(Clone, Debug, PartialEq)]
pub struct CreateDrawn {
    pub class: ItemType,
    /// `item.id` (0 until `CreateEnv::id_draws`)
    pub id: i32,
    /// What `OutfitRNG` was seeded with for `synchWithVisual`.
    pub outfit_seed: i32,
    /// a padlock's `keyId` (-1 otherwise)
    pub key_id: i32,
    pub model_index: i32,
    /// `Clothing.getPalette()` (clothing and wristwatches)
    pub palette: Option<String>,
    /// an alarm's `alarmHour`, `alarmMinutes` (-1 when not randomized)
    pub alarm: Option<(i32, i32)>,
    /// a radio's preset count and, when it has none, its channel
    pub radio: Option<(usize, i32)>,
    /// a map's `mapID`
    pub map_id: Option<String>,
}

impl InventoryItemFactory<'_> {
    /// The sprites `Moveable.ReadFromWorldSprite` gives a flatpack colour (three `Rand.Next(0.7F, 1.0F)`), from the
    /// world's sprite manager.
    pub fn set_flatpack_sprites(
        &mut self,
        sm: &crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
        alias: &crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    ) {
        self.env.flatpack_sprites = sm
            .named_map
            .iter()
            .filter(|(_, r)| {
                let spr = sm.sprite(**r);
                spr.properties.has_str(alias, "IsMoveAble")
                    && !spr.properties.has_str(alias, "CustomItem")
                    && spr.sprite_grid.is_some()
            })
            .map(|(n, _)| n.clone())
            .collect();
        self.env.moveable_weights = (sm.named_map.iter())
            .filter_map(|(n, r)| Some((n.clone(), MoveableSprite::of(sm, alias, *r)?.weight)))
            .collect();
    }

    /// The categorized channels of the world's `ZomboidRadio` (`GetChannelList`).
    pub fn set_radio_channels(
        &mut self,
        names: &crate::zombie::radio::zomboid_radio::ChannelNames,
    ) {
        self.env.radio_channels = names
            .categorized_channels
            .iter()
            .map(|(c, m)| (c.clone(), m.keys().copied().collect()))
            .collect();
    }

    /// `MapDefinitions.definitions.size()` (the `LootMaps.Init` keys).
    pub fn set_map_definitions(&mut self, count: i32) {
        self.env.map_definitions = count;
    }
}

impl CreateEnv {
    /// zombie.inventory.types.Moveable.ReadFromWorldSprite: its draws (the flatpack colour of a sprite-grid sprite).
    fn read_from_world_sprite(&self, sprite: Option<&str>, rand: &mut dyn ItemRand) {
        if sprite.is_some_and(|s| self.flatpack_sprites.contains(s)) {
            // this.setColor(new Color(Rand.Next(0.7F, 1.0F), Rand.Next(0.7F, 1.0F), Rand.Next(0.7F, 1.0F)))
            rand.next_float(0.7, 1.0);
            rand.next_float(0.7, 1.0);
            rand.next_float(0.7, 1.0);
        }
    }

    /// zombie.radio.devices.DeviceData.generatePresets then setRandomChannel: one `Rand.Next(1000)` per channel of
    /// the Emergency and Radio categories (Amateur too when two-way, Military when high tier) inside the device's
    /// range, which adds a preset when under the category's chance; a television takes its category's channels
    /// without a draw. Then `Rand.Next(0, presets)`, or with no preset `Rand.Next(min, max)` rounded down to 200.
    fn radio_draws(&self, r: &RadioScript, rand: &mut dyn ItemRand) -> (usize, i32) {
        let list = |c: &str| self.radio_channels.get(c).cloned().unwrap_or_default();
        let in_range = |f: &i32| *f >= r.min && *f <= r.max;
        let mut presets = 0usize;
        if r.television {
            presets += list("Television").iter().filter(|f| in_range(f)).count();
        } else {
            let mut chance = if r.two_way { 100 } else { 300 };
            if r.high_tier {
                chance = 800;
            }
            for f in list("Emergency") {
                if in_range(&f) && rand.next(1000) < chance {
                    presets += 1;
                }
            }
            let chance = if r.two_way { 100 } else { 800 };
            for f in list("Radio") {
                if in_range(&f) && rand.next(1000) < chance {
                    presets += 1;
                }
            }
            if r.two_way {
                for f in list("Amateur") {
                    if in_range(&f) && rand.next(1000) < chance {
                        presets += 1;
                    }
                }
            }
            if r.high_tier {
                for f in list("Military") {
                    if in_range(&f) && rand.next(1000) < 10 {
                        presets += 1;
                    }
                }
            }
        }
        if presets > 0 {
            // the preset's frequency depends on the HashMap order of the channel lists: not modelled
            rand.next_range(0, presets as i32);
            (presets, -1)
        } else {
            let channel = rand.next_range(r.min, r.max);
            (0, channel - channel % 200)
        }
    }

    /// The `Rand` draws of zombie.scripting.objects.Item.InstanceItem (null, isFirstTimeCreated), in the original
    /// order: the class branch (a padlock's key id, a clothing palette and `Clothing`'s colour, `AlarmClock` /
    /// `AlarmClockClothing.randomizeAlarm`, a radio's presets and channel, `Moveable.ReadFromWorldSprite`,
    /// `MapDefinitions.pickRandom`), GameEntityFactory.CreateInventoryItemEntity (FluidContainer.readFromScript), then
    /// `OutfitRNG.setSeed(Rand.Next(Integer.MAX_VALUE))` around `synchWithVisual` (its `modelIndex` draw). The caller
    /// runs `InventoryItem.initialiseItem` after it. `full_type` is the script's. An `Err` for a script with an
    /// `ItemConfig` (NOT PORTED: `Randomizer.execute`) or a draw this port does not model.
    pub(crate) fn instance_draws(
        &self,
        full_type: &str,
        class: ItemType,
        s: &CreateScript,
        rand: &mut dyn ItemRand,
    ) -> Result<CreateDrawn, String> {
        if s.item_config {
            return Err(format!(
                "not ported: ItemConfigurator.ConfigureItemOnCreate ({full_type})"
            ));
        }
        let mut d = CreateDrawn {
            class,
            id: 0,
            outfit_seed: 0,
            key_id: -1,
            model_index: -1,
            palette: None,
            alarm: None,
            radio: None,
            map_id: None,
        };
        // Item.InstanceItem: the class branch
        match class {
            ItemType::Key => {
                if s.padlock {
                    d.key_id = rand.next(10_000_000);
                }
            }
            ItemType::AlarmClock => {
                // AlarmClock.randomizeAlarm
                let hour = rand.next_range(0, 23);
                let minutes = rand.next_range(0, 59) / 10 * 10;
                rand.next(6);
                d.alarm = Some((hour, minutes));
            }
            ItemType::Clothing | ItemType::AlarmClockClothing => {
                if !s.palettes.is_empty() {
                    let ran = rand.next(s.palettes.len() as i32);
                    d.palette = s.palettes.get(ran as usize).cloned();
                }
                // Clothing.<init>: this.col = new Color(Rand.Next(255), Rand.Next(255), Rand.Next(255))
                rand.next(255);
                rand.next(255);
                rand.next(255);
                if class == ItemType::AlarmClockClothing {
                    // AlarmClockClothing.randomizeAlarm: `isDigital` is false for a full type with "Classic"
                    d.alarm = Some((-1, -1));
                    if !self.last_stand && !full_type.contains("Classic") {
                        let hour = rand.next_range(0, 23);
                        let minutes = rand.next_range(0, 59) / 10 * 10;
                        rand.next(15);
                        d.alarm = Some((hour, minutes));
                    }
                }
                if d.palette.is_none() {
                    d.palette = Some("Trousers_White".to_string());
                }
            }
            // Radio.ReadFromWorldSprite (its own override) draws nothing
            ItemType::Radio => d.radio = Some(self.radio_draws(&s.radio, rand)),
            ItemType::Moveable => {
                self.read_from_world_sprite(s.world_object_sprite.as_deref(), rand)
            }
            ItemType::Map => {
                if crate::zombie::util::string_utils::is_null_or_whitespace(s.map.as_deref()) {
                    // MapDefinitions.pickRandom: "Default" without definitions, else PZArrayUtil.pickRandom
                    // (which id the draw picks is not modelled: `None`)
                    d.map_id = if self.map_definitions > 0 {
                        rand.next(self.map_definitions);
                        None
                    } else {
                        Some("Default".to_string())
                    };
                } else {
                    d.map_id = s.map.clone();
                }
            }
            _ => {}
        }
        // GameEntityFactory.CreateInventoryItemEntity: FluidContainer.readFromScript is the only component that draws
        if s.has_components {
            if s.fluid_blocks > 1 {
                return Err(format!(
                    "not ported: two FluidContainer blocks ({full_type})"
                ));
            }
            if let Some(f) = &s.fluid {
                // `getInitialFluids() != null && !isEmpty() && getInitialAmount() > 0`, then getInitialAmount() again
                let initial_amount = |rand: &mut dyn ItemRand| {
                    if !f.initial_amount_set {
                        f.capacity
                    } else if f.initial_amount_min == f.initial_amount_max {
                        f.initial_amount_min
                    } else {
                        rand.next_float(f.initial_amount_min, f.initial_amount_max)
                    }
                };
                if f.initial_fluids > 0 && initial_amount(rand) > 0.0 {
                    initial_amount(rand);
                    if f.initial_fluids != 1 && f.initial_fluids_is_random {
                        rand.next(f.initial_fluids as i32);
                    }
                }
            }
        }
        // OutfitRNG.setSeed(Rand.Next(Integer.MAX_VALUE)); synchWithVisual; OutfitRNG.setSeed(seed)
        d.outfit_seed = rand.next(i32::MAX);
        // InventoryItem.synchWithVisual: a fresh item (modelIndex -1) picks a model index
        if class == ItemType::Weapon && s.weapon_sprites.is_some() {
            d.model_index = rand.next(s.weapon_sprites.unwrap_or(0));
        } else if s.static_models.is_some() || s.world_static_models.is_some() {
            let max_index = match (s.static_models, s.world_static_models) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) => a,
                (None, b) => b.unwrap_or(0),
            };
            d.model_index = rand.next(max_index);
        }
        Ok(d)
    }

    /// The end of zombie.inventory.InventoryItemFactory.createItemInternal: `item.id = Rand.Next(2146250223) +
    /// 1233423` and, for a `Moveables.<sprite>` type, ReadFromWorldSprite of that sprite.
    pub(crate) fn id_draws(
        &self,
        d: &mut CreateDrawn,
        mov_name: Option<&str>,
        rand: &mut dyn ItemRand,
    ) {
        d.id = rand.next(2_146_250_223).wrapping_add(1_233_423);
        if mov_name.is_some() {
            self.read_from_world_sprite(mov_name, rand);
        }
    }
}

/// The `movName` of zombie.inventory.InventoryItemFactory.createItemInternal: the sprite of a `Moveables.<sprite>`
/// type (made from the `Moveables.Moveable` script).
pub(crate) fn moveable_name(item_type: &str) -> Option<&str> {
    if !item_type.starts_with("Moveables.") || item_type.eq_ignore_ascii_case("Moveables.Moveable")
    {
        return None;
    }
    java::split_char(item_type, '.').get(1).copied()
}

impl InventoryItemFactory<'_> {
    /// The `Rand` draws of zombie.inventory.InventoryItemFactory.CreateItem (short), in the original order:
    /// `createItemInternal(fullType, 1.0F, false, false)` -> `Item.InstanceItem(null, false)`
    /// (`CreateEnv::instance_draws`), then `CreateEnv::id_draws`. `InventoryItem.initialiseItem` (the script's Lua
    /// `OnCreate`, which draws too) runs only on the game, loader or server main thread, never on the World Streamer
    /// thread a chunk load runs on: not run here. `Ok(None)` (nothing drawn) where CreateItem returns null.
    pub fn create_draws(
        &self,
        registry_id: i16,
        rand: &mut dyn ItemRand,
    ) -> Result<Option<CreateDrawn>, String> {
        let Some(info) = self.dictionary.items.get(&registry_id) else {
            return Ok(None);
        };
        if info.obsolete || info.removed {
            return Ok(None);
        }
        let full_type = info.full_type.as_str();
        let script = if full_type.starts_with("Moveables.") {
            "Moveables.Moveable"
        } else {
            full_type
        };
        let Some(si) = self.scripts.get(script) else {
            return Ok(None);
        };
        let Some(class) = si.item_type else {
            return Ok(None);
        };
        let mut d = self.env.instance_draws(script, class, &si.draws, rand)?;
        self.env.id_draws(&mut d, moveable_name(full_type), rand);
        Ok(Some(d))
    }
}
