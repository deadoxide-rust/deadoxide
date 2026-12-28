//! What the loot rolls read of a running game: the registries a world load fills (recorded media, radio channels,
//! sprites) and the loaded world around the container (zombie density, zones, the sprites on the square and in its
//! room, the object the container belongs to, the building's keys). Every one of them is empty headless, where the rolls
//! run as a standalone `ItemPickerJava` does.
use super::*;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::population_spawn::loot_zombie_intensity;
use crate::zombie::scripting::logic::item_code_on_create::{
    on_create, subjects, OnCreateItem, PrintMedia,
};

/// zombie.radio.media.RecordedMedia as `init` leaves it: its `indexes`, and per category the media that can spawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LootMedia {
    /// `indexes`: the media ids, an item's `recordedMediaIndex` is a position in it.
    pub indexes: Vec<String>,
    /// `retailCdSpawnTable` and `retailVhsSpawnTable`: the media of `CDs` and `Retail-VHS` by `getSpawning()`.
    retail_cds: [Vec<i16>; 3],
    retail_vhs: [Vec<i16>; 3],
    /// `categorizedMap.get("Home-VHS")`
    home_vhs: Vec<i16>,
    /// `homeVhsSpawned`
    pub home_vhs_spawned: Vec<i16>,
}

impl LootMedia {
    /// `RecordedMedia.register(category, id, itemDisplayName, spawning)` for every entry in registration order, then the
    /// spawn tables of `init`. `indexes` is what `load` read from `recorded_media.bin` (empty in a new game).
    pub fn new(indexes: Vec<String>, entries: &[(String, String, i32)]) -> Self {
        let mut m = LootMedia {
            indexes,
            ..Self::default()
        };
        let mut seen = HashSet::new();
        for (category, id, spawning) in entries {
            if !seen.insert(id) {
                continue;
            }
            let index = match m.indexes.iter().position(|i| i == id) {
                Some(i) => i as i16,
                None => {
                    m.indexes.push(id.clone());
                    (m.indexes.len() - 1) as i16
                }
            };
            let table = match spawning {
                1 | 2 => *spawning as usize,
                _ => 0,
            };
            match category.as_str() {
                "CDs" => m.retail_cds[table].push(index),
                "Retail-VHS" => m.retail_vhs[table].push(index),
                "Home-VHS" => m.home_vhs.push(index),
                _ => {}
            }
        }
        m
    }

    /// RecordedMedia.getRandomFromCategory
    fn random_from_category<R: JavaRandom>(
        &mut self,
        cat: &str,
        rand: &mut LootRand<R>,
    ) -> Result<Option<i16>, String> {
        let table = match cat {
            "CDs" => &self.retail_cds,
            "Retail-VHS" => &self.retail_vhs,
            "Home-VHS" => {
                if self.home_vhs.is_empty() || rand.next_range(0, 1000) >= 200 {
                    return Ok(None);
                }
                let pick = self.home_vhs[rand.next_range(0, self.home_vhs.len() as i32) as usize];
                if self.home_vhs_spawned.contains(&pick) {
                    return Ok(None);
                }
                self.home_vhs_spawned.push(pick);
                return Ok(Some(pick));
            }
            _ => return Err(unported(format!("recorded media category {cat}"))),
        };
        if table.iter().all(Vec::is_empty) {
            // `categorizedMap.containsKey(cat)` is false
            return Ok(None);
        }
        let chance = rand.next_range(0, 1000);
        let mut list = match chance {
            ..100 => &table[2],
            100..400 => &table[1],
            _ => &table[0],
        };
        if list.is_empty() {
            list = &table[0];
        }
        if list.is_empty() {
            return Err("EXC java.lang.IndexOutOfBoundsException".into());
        }
        Ok(Some(list[rand.next_range(0, list.len() as i32) as usize]))
    }
}

/// What `Moveable.ReadFromWorldSprite` reads of a sprite with `IsMoveAble`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveableSprite {
    /// `PickUpWeight / 10`, or 1
    pub weight: f32,
    /// No `CustomItem` and part of a sprite grid: the item is a flatpack of a random colour.
    pub flatpack: bool,
}

impl MoveableSprite {
    /// The sprite `r`, `None` without `IsMoveAble`.
    pub fn of(sm: &IsoSpriteManager, alias: &TilePropertyAliasMap, r: SpriteRef) -> Option<Self> {
        let spr = sm.sprite(r);
        let p = &spr.properties;
        if !p.has_str(alias, "IsMoveAble") {
            return None;
        }
        let weight = match p.get(alias, "PickUpWeight") {
            // an unreadable number throws inside `ReadFromWorldSprite`, which then changed nothing
            Some(w) => parse_float(w)? / 10.0,
            None => 1.0,
        };
        let flatpack = !p.has_str(alias, "CustomItem") && spr.sprite_grid.is_some();
        Some(MoveableSprite { weight, flatpack })
    }
}

/// The registries of the running game (all empty headless).
#[derive(Clone, Debug, Default)]
pub struct LootWorld {
    /// `ZomboidRadio.getInstance().getRecordedMedia()`
    pub media: LootMedia,
    /// `ZomboidRadio.GetChannelList(category)`: the frequencies of each category. Their HashMap order, which picks the
    /// preset a radio is tuned to, is not modelled.
    pub radio_channels: HashMap<String, Vec<i32>>,
    /// `IsoSpriteManager.instance.namedMap`, the sprites with `IsMoveAble`.
    pub moveable_sprites: HashMap<String, MoveableSprite>,
    /// `IsoWorld.getZombiesDisabled()`
    pub zombies_disabled: bool,
    /// `SurvivorFactory`'s female forenames, male forenames and surnames, counted. `Some` on the thread of a running
    /// game, where `Item.InstanceItem` also runs the item's `OnCreate` (`InventoryItem.initialiseItem`).
    pub survivor_names: Option<[i32; 3]>,
}

impl LootWorld {
    /// The sprites of the loaded tile definitions an item can be a moveable of.
    pub fn set_moveable_sprites(&mut self, sm: &IsoSpriteManager, alias: &TilePropertyAliasMap) {
        self.moveable_sprites = sm
            .named_map
            .iter()
            .filter_map(|(name, r)| Some((name.clone(), MoveableSprite::of(sm, alias, *r)?)))
            .collect();
    }
}

/// The object a container belongs to (`ItemContainer.parent`), as `isItemAllowed`, `isFridge` and `isPowered` read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LootParent {
    /// The sprite's `CustomName` and `GroupName`.
    pub custom_name: Option<String>,
    pub group_name: Option<String>,
    /// The sprite's `IsFridge`.
    pub is_fridge: bool,
    /// `parent instanceof IsoMannequin`
    pub mannequin: bool,
    /// `ItemContainer.isPowered()`
    pub powered: bool,
}

/// The loaded world around the container being filled (all empty headless).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LootSurroundings {
    /// The raw `zombieIntensity` of the IsoMetaChunk `getZombieDensityFactor` reads (`None`: no chunk).
    pub zombie_intensity: Option<u8>,
    /// That chunk is the player's (`ItemPickerJava.player != null`, single player): the container of a bag, which has
    /// no square, reads it too.
    pub intensity_of_player: bool,
    /// `metaGrid.getZonesAt(x, y, 0)`: type and name.
    pub zones: Vec<(Option<String>, Option<String>)>,
    /// The sprite names of the square's objects.
    pub square_sprites: Vec<String>,
    /// The sprite names of the objects in the bounds of the square's RoomDef, on its level (loaded squares only).
    pub room_sprites: Vec<String>,
    pub parent: Option<LootParent>,
}

/// zombie.scripting.objects.Item.ignoreZombieDensity
pub(super) fn ignore_zombie_density(item: &Item) -> Result<bool, String> {
    Ok(script_item_type(item)? == ItemType::Food
        || has_tag(item, "IgnoreZombieDensity")
        || has_tag(item, "IsMemento")
        || script_str(item, "displayCategory") == Some("Memento"))
}

impl<R: JavaRandom> LootRoller<'_, R> {
    /// ItemPickerJava.getZombieDensityFactor (`bag`: for the container of a bag, whose `sourceGrid` is null).
    pub(super) fn zombie_density_factor(&mut self, dist: &ItemPickerContainer, bag: bool) -> f32 {
        let effect = self.sandbox.get_int("ZombiePopLootEffect").unwrap_or(0);
        if dist.ignore_zombie_density || effect == 0 {
            return 0.0;
        }
        let mut density = 0.0f32;
        if let (Some(raw), true) = (
            self.around.zombie_intensity,
            !bag || self.around.intensity_of_player,
        ) {
            density = loot_zombie_intensity(raw, &mut self.rand);
            if self.world.zombies_disabled {
                density = 400.0;
            }
        }
        density.min(self.picker.zombie_density_cap) * effect as f32
    }

    /// zombie.inventory.InventoryItem.initialiseItem: the script's `OnCreate`.
    pub(super) fn initialise_item(
        &mut self,
        script: &Item,
        made: &mut LootItem,
        display: &str,
    ) -> Result<(), String> {
        let (Some(names), Some(function)) =
            (self.world.survivor_names, script_str(script, "luaCreate"))
        else {
            return Ok(());
        };
        let item = OnCreateItem {
            has_tag: &|t| has_tag(script, t),
            literature: made.class == ItemType::Literature,
            book_subjects: subjects(script, "book_subject"),
            magazine_subjects: subjects(script, "magazine_subject"),
            names,
            year: 1993 + self.sandbox.get_int("StartYear").unwrap_or(1) - 1,
        };
        let written = on_create(java::trim(function), &item, &mut self.rand)?;
        if let Some(print) = written.print {
            made.print = Some(self.printed(print, display)?);
        }
        Ok(())
    }

    fn printed(&self, p: PrintMedia, display: &str) -> Result<(String, PrintMedia), String> {
        let name = p.name(display, &mut self.startup.translator.borrow_mut())?;
        Ok((name, p))
    }

    /// What `container.getParent()` accepts: `IsoObject.isItemAllowedInContainer` (a mannequin's; a washer or dryer takes
    /// anything while it is not running), a toaster and a coffee maker.
    pub(super) fn parent_allows(&self, item: &LootItem) -> Result<bool, String> {
        let Some(parent) = &self.around.parent else {
            return Ok(true);
        };
        let script = self.script(item.script)?;
        if parent.mannequin {
            let worn = is_clothing(item.class) && script_complex(script, "bodylocation").is_some();
            let carried = item.class == ItemType::Container
                && script_complex(script, "canbeequipped").is_some();
            if !worn && !carried {
                return Ok(false);
            }
        }
        if parent.custom_name.as_deref() == Some("Toaster") && !has_tag(script, "FitsToaster") {
            return Ok(false);
        }
        let coffee = matches!(parent.group_name.as_deref(), Some("Coffee" | "Espresso"));
        Ok(!coffee || has_tag(script, "CoffeeMaker"))
    }

    /// The container type `Food.setAutoAge` ages by: an object with `IsFridge` is a fridge whatever its container's type
    /// (`ItemContainer.isFridge`), unless that is a freezer.
    pub(super) fn age_type(&self, outermost: &LootContainer) -> String {
        let parent_fridge = self.around.parent.as_ref().is_some_and(|p| p.is_fridge);
        if parent_fridge && outermost.type_name != "freezer" && outermost.type_name != "none" {
            return "fridge".to_string();
        }
        outermost.type_name.clone()
    }

    /// `if (container.getType().equals("freezer") && food.isFreezing()) food.freeze()`
    pub(super) fn freeze_in_freezer(&self, container: &mut LootContainer, idx: usize) {
        let powered = self.around.parent.as_ref().is_some_and(|p| p.powered);
        if container.type_name != "freezer" || !powered {
            return;
        }
        if let Some(food) = container.items[idx].food.as_mut() {
            if food.can_be_frozen && food.freezing_time < 100.0 {
                food.set_freezing_time(100.0);
            }
        }
    }

    /// ItemContainer.getCountTagRecurse
    fn count_tag_recurse(&self, c: &LootContainer, tag: &str) -> Result<i32, String> {
        let mut n = 0;
        for i in &c.items {
            if has_tag(self.script(i.script)?, tag) {
                n += 1;
            }
            if let Some(inner) = &i.inner {
                n += self.count_tag_recurse(inner, tag)?;
            }
        }
        Ok(n)
    }

    /// ItemPickerJava's handling of a key it spawned, at `idx` of the container `path` leads to in `root`. A building
    /// key takes the key id of the building the outermost container stands in (`Key.takeKeyId`; a random one without a
    /// BuildingDef) and stays while the building gave out few keys and the container holds no other; a car key is
    /// removed: no vehicle is ported, and with none `spawnLootCarKey` removes it. `KeyNamer.nameKey` (the key's name
    /// and origin; it draws nothing) is NOT PORTED. True when the key leaves the container.
    pub(super) fn spawned_key_removed(
        &mut self,
        script: &Item,
        full_type: &str,
        corpse: bool,
        root: &mut LootContainer,
        path: &[usize],
        idx: usize,
    ) -> Result<bool, String> {
        let mut removed = false;
        if has_tag(script, "BuildingKey") {
            removed = true;
            if !corpse {
                let building = root.square.and_then(|s| s.room).map(|r| r.building);
                let def = building.and_then(|b| self.buildings[b].def);
                let key_id = match def {
                    Some(d) => d.key_id,
                    None => self.rand.next(10_000_000),
                };
                container_at_mut(root, path).items[idx].key_id = key_id;
                if let (Some(b), Some(d)) = (building, def) {
                    let per = if path.is_empty() { 10 } else { 5 };
                    let max_keys = (self.buildings[b].rooms.len() as i32 / per + 1).max(2);
                    if d.key_spawned <= max_keys
                        && self.count_tag_recurse(root, "BuildingKey")? <= 1
                    {
                        self.buildings[b].def = Some(LootBuildingDef {
                            key_spawned: d.key_spawned + 1,
                            ..d
                        });
                        removed = false;
                    }
                }
            }
        }
        if full_type == "Base.CarKey" || has_tag(script, "CarKey") {
            removed = true;
        }
        Ok(removed)
    }

    /// The recorded media of an item it spawned (`getRandomFromCategory(recordedMediaCat)`) at `idx` of the container
    /// `path` leads to in `root`. Without a medium the item is removed, a home tape is replaced by a retail one
    /// (`Base.VHS_Retail`), and the roll ends: false.
    pub(super) fn set_recorded_media(
        &mut self,
        root: &mut LootContainer,
        path: &[usize],
        idx: usize,
        cat: &str,
    ) -> Result<bool, String> {
        if let Some(m) = self.world.media.random_from_category(cat, &mut self.rand)? {
            container_at_mut(root, path).items[idx].media_index = Some(m);
            return Ok(true);
        }
        container_at_mut(root, path).items.remove(idx);
        if cat.eq_ignore_ascii_case("Home-VHS") {
            let retail = self
                .world
                .media
                .random_from_category("Retail-VHS", &mut self.rand)?;
            if let Some(m) = retail {
                if let Some(i) = self.spawn_item(root, path, "Base.VHS_Retail")? {
                    container_at_mut(root, path).items[i].media_index = Some(m);
                }
            }
        }
        Ok(false)
    }

    /// ItemPickerJava.onCreateRegion(item, getSquareRegion(square)) and RecipeCodeHelper.nameNewspaper: a paper of
    /// the region's list (`Rand.Next(list)`), then an issue (`Rand.Next(issues)`; a `NewspaperNew` item takes the
    /// last issue after drawing). The region is the name of the square's `Region` zone, else "General".
    pub(super) fn on_create_region(
        &mut self,
        newest: bool,
    ) -> Result<(String, PrintMedia), String> {
        // ItemGenerationConstants.REGIONAL_PAPERS: places in NEWSPAPERS
        let region = self
            .around
            .zones
            .iter()
            .find(|(t, _)| t.as_deref() == Some("Region"))
            .and_then(|(_, n)| n.as_deref());
        let papers: &[usize] = match region {
            Some("Louisville") => &[2, 0],
            Some("MarchRidge") => &[2, 1],
            Some("Muldraugh") => &[0],
            _ => &[1, 0],
        };
        let paper = self.rand.next(papers.len() as i32);
        let print = PrintMedia::newspaper(papers[paper as usize], newest, &mut self.rand);
        self.printed(print, "")
    }

    /// zombie.inventory.types.Moveable.ReadFromWorldSprite of the script's `WorldObjectSprite`: the weight the instance
    /// takes (`None`: no such sprite) and the flatpack colour's three draws.
    pub(super) fn read_from_world_sprite(&mut self, script: &Item) -> Option<f32> {
        let s = *self
            .world
            .moveable_sprites
            .get(script_str(script, "worldObjectSprite")?)?;
        if s.flatpack {
            for _ in 0..3 {
                self.rand.next_float(0.7, 1.0);
            }
        }
        Some(s.weight)
    }

    /// The `Radio` branch of `Item.InstanceItem`: `DeviceData.setMinChannelRange` / `setMaxChannelRange` (each outside
    /// 200..=1000000 falls back to its bound), `generatePresets` (a draw per channel of the device's categories inside
    /// its range; a television takes its channels without one) and `setRandomChannel`: one of the presets, or
    /// `Rand.Next(min, max)` rounded down to a multiple of 200 without any. The preset drawn depends on the HashMap order
    /// of the channel list, which is not modelled: the first one is tuned to (PLACEHOLDER).
    pub(super) fn radio_random_channel(&mut self, script: &Item) -> i32 {
        let bound = |v: i32, fallback: i32| {
            if (200..=1_000_000).contains(&v) {
                v
            } else {
                fallback
            }
        };
        let min = bound(script_int(script, "minChannel"), 200);
        let max = bound(script_int(script, "maxChannel"), 1_000_000);
        let two_way = script_bool(script, "twoWay");
        let high_tier = script_bool(script, "isHighTier");
        let emergency = match (high_tier, two_way) {
            (true, _) => 800,
            (false, true) => 100,
            (false, false) => 300,
        };
        let radio = if two_way { 100 } else { 800 };
        let mut lists: Vec<(&str, Option<i32>)> = Vec::new();
        if script_bool(script, "isTelevision") {
            lists.push(("Television", None));
        } else {
            lists.push(("Emergency", Some(emergency)));
            lists.push(("Radio", Some(radio)));
            if two_way {
                lists.push(("Amateur", Some(radio)));
            }
            if high_tier {
                lists.push(("Military", Some(10)));
            }
        }
        let mut presets = Vec::new();
        for (category, chance) in lists {
            let Some(list) = self.world.radio_channels.get(category) else {
                continue;
            };
            for f in list.iter().filter(|f| (min..=max).contains(*f)) {
                if chance.is_none_or(|c| self.rand.next(1000) < c) {
                    presets.push(*f);
                }
            }
        }
        if presets.is_empty() {
            let channel = self.rand.next_range(min, max);
            return channel - channel % 200;
        }
        self.rand.next_range(0, presets.len() as i32);
        presets[0]
    }
}
