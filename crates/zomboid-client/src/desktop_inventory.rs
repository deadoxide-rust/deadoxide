//! Session-only, explicit local inventory panel. World furniture is imported
//! from already explored saved containers, never generated or written back.
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
use zomboid_engine::{
    java::Random,
    java_nio::{read_string, ByteBuffer, ByteBufferWriter},
    se::krka::kahlua::j2se::kahlua_table_impl::LuaValue,
    zombie::{
        characters::{
            player_inventory::{self, TransferOutcome},
            player_runtime::LocalPlayer,
        },
        core::random::rand_abstract::RandAbstract,
        game_time::GameTime,
        inventory::{
            inventory_item::ItemType,
            runtime::{ContainerId, ItemId, LiveItem, Scripts, World},
        },
        iso::chunk_save::WORLD_VERSION,
        sandbox_options::SandboxOptions,
        world::dictionary_data::DictionaryData,
    },
};
use zomboid_scene::{
    scene::Scene,
    world_inventory::{NativeContainerEdit, SavedWorldContainer, WorldContainerKey},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryColumn {
    Player,
    Other,
}

#[derive(Clone, Debug)]
pub struct InventoryRow {
    pub name: String,
    pub favorite: bool,
}

#[derive(Clone, Debug)]
pub struct InventoryRows {
    pub player: Vec<InventoryRow>,
    pub other: Vec<InventoryRow>,
    pub other_name: Option<String>,
    pub selected_column: InventoryColumn,
    pub selected_row: usize,
    pub carry_weight: f32,
    pub max_weight: i32,
    pub other_index: usize,
    pub other_count: usize,
}

#[derive(Clone)]
struct CachedContainer {
    // Exact bytes are the fingerprint: no hash collisions or reliance on a
    // chunk vector index. A changed fingerprint is never silently reimported.
    source: SavedWorldContainer,
    result: Result<ContainerId, String>,
    native_baseline: Option<Result<Vec<u8>, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VisibleContainer {
    handle: ContainerId,
    key: Option<WorldContainerKey>,
}

pub struct DesktopInventory {
    pub open: bool,
    pub status: String,
    dictionary: Option<DictionaryData>,
    demo: bool,
    readonly_fallback: bool,
    floor_handle: Option<ContainerId>,
    loaded_floor_keys: HashSet<WorldContainerKey>,
    demo_anchor: Option<(i32, i32, i32)>,
    demo_handle: Option<ContainerId>,
    cached: HashMap<WorldContainerKey, CachedContainer>,
    visible: Vec<VisibleContainer>,
    other_index: usize,
    selected_column: InventoryColumn,
    selected_row: usize,
    pending_transfer: Option<(ItemId, ContainerId, ContainerId)>,
}

/// E67 can construct more Java inventory classes than the desktop player can
/// equip or simulate. Never infer player support from Java's class alone.
pub(crate) fn validate_desktop_item_class(item: &LiveItem) -> Result<(), String> {
    use zomboid_engine::zombie::inventory::runtime::item::{
        is_clean_clothing, is_native_stock_weapon, Kind,
    };
    if item.mirror.is_some() {
        return Ok(());
    }
    match (&item.kind, item.item_type) {
        (Kind::Clothing(_), ItemType::Clothing) if is_clean_clothing(&item.full_type) => Ok(()),
        (Kind::WindowTool, ItemType::Weapon) if is_native_stock_weapon(&item.full_type) => Ok(()),
        (
            Kind::GeneralClothing(_)
            | Kind::AlarmClockClothing(_, _)
            | Kind::HandWeapon(_)
            | Kind::WeaponPart(_)
            | Kind::AlarmClock(_),
            _,
        )
        | (
            _,
            ItemType::Clothing
            | ItemType::Weapon
            | ItemType::WeaponPart
            | ItemType::AlarmClock
            | ItemType::AlarmClockClothing,
        ) => Err(format!(
            "not ported: desktop player inventory class ({})",
            item.full_type
        )),
        _ => Ok(()),
    }
}

/// What `perform_craft_recipe` reports for a performed craft: three text parts, as it builds them.
pub type CraftOutcome = (String, Vec<String>, Vec<String>);

impl DesktopInventory {
    /// A saved world must supply its own dictionary. Without a save, only an
    /// explicitly requested demo can create fixture items.
    pub fn new(save_dir: Option<&Path>, demo: bool) -> Result<Self, String> {
        let dictionary = save_dir
            .map(|dir| {
                let path = dir.join("WorldDictionary.bin");
                let bytes = zomboid_engine::vfs::read(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                DictionaryData::load_from_byte_buffer(&bytes)
            })
            .transpose()?;
        Ok(Self {
            open: false,
            status: String::new(),
            dictionary,
            demo,
            readonly_fallback: false,
            floor_handle: None,
            loaded_floor_keys: HashSet::new(),
            demo_anchor: None,
            demo_handle: None,
            cached: HashMap::new(),
            visible: Vec::new(),
            other_index: 0,
            selected_column: InventoryColumn::Player,
            selected_row: 0,
            pending_transfer: None,
        })
    }

    /// Enable read-only E67 world-container fallback (and appliance/floor discovery)
    /// for interactive/screenshot sessions that do not use `--native-export`.
    pub fn set_readonly_fallback(&mut self, enabled: bool) {
        self.readonly_fallback = enabled;
    }

    pub(crate) fn scripts<'a>(&self, scene: &'a Scene) -> Result<Scripts<'a>, String> {
        let manager = &scene
            .state
            .as_ref()
            .ok_or("missing engine world")?
            .world
            .scripts;
        Ok(match &self.dictionary {
            Some(dictionary) => Scripts::from_dictionary(manager, dictionary),
            None => Scripts::new(manager),
        })
    }

    /// Refresh access using the player's resolved square, not the camera.
    /// Existing arena handles are reused when the original raw bytes agree.
    /// Rejected containers are cached as well, so no repeated factory draws.
    pub fn refresh(
        &mut self,
        scene: &Scene,
        player: &mut LocalPlayer,
        rng: &mut RandAbstract<Random>,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
    ) -> Result<(), String> {
        let previous = self.visible.get(self.other_index).copied();
        self.visible.clear();
        let Some(square) = player.current_square else {
            self.other_index = 0;
            self.clamp_selection(player);
            return Ok(());
        };
        if self.demo {
            if self.demo_handle.is_none() {
                let scripts = self.scripts(scene)?;
                let root = player.inventory.root;
                let result = player.inventory.with_world_rng(
                    &scripts,
                    sandbox,
                    clock,
                    multiplier,
                    rng,
                    |w| {
                        player_inventory::carry_weight(w, root)?;
                        // Validate fixture scripts and IDs with a staged load before
                        // mutating the live arena or consuming caller RNG.
                        let mut staged = stage_world(w);
                        let c = make_demo(&mut staged)?;
                        validate_container(&staged, c, Some(w))?;
                        let handle = rollback_append(w, |w| {
                            let c = make_demo(w)?;
                            validate_container(w, c, None)?;
                            Ok(c)
                        })?;
                        Ok(handle)
                    },
                )?;
                self.demo_handle = Some(result);
                self.demo_anchor = Some(square);
                self.status = "Demo crate (session only)".into();
            }
            if self.demo_anchor == Some(square) {
                if let Some(handle) = self.demo_handle {
                    self.visible.push(VisibleContainer { handle, key: None });
                }
            }
        } else if self.dictionary.is_some() {
            let scripts = self.scripts(scene)?;
            let keys = player.inventory.key_ids();
            let sources =
                scene.reachable_world_containers_with_keys(square, &keys, self.readonly_fallback);
            for source in sources {
                let key = source.key;
                if let Some(cached) = self.cached.get(&key) {
                    if cached.source != source {
                        self.status = format!(
                            "{}: saved container changed; session handle hidden",
                            source.type_name
                        );
                        continue;
                    }
                    if let Ok(handle) = &cached.result {
                        self.visible.push(VisibleContainer {
                            handle: *handle,
                            key: Some(key),
                        });
                    }
                    continue;
                }
                let version = chunk_version(scene, key.square);
                let mut native_baseline = None;
                let readonly_fallback = self.readonly_fallback;
                let result = if version == Some(WORLD_VERSION) {
                    player.inventory.with_world_rng(
                        &scripts,
                        sandbox,
                        clock,
                        multiplier,
                        rng,
                        |w| match import_saved(w, &source) {
                            Ok(c) => {
                                let mut native = ByteBufferWriter::new();
                                native_baseline = Some(
                                    w.container_save(c, &mut native)
                                        .map(|_| native.bytes().to_vec()),
                                );
                                Ok(c)
                            }
                            Err(e) if readonly_fallback => {
                                native_baseline = None;
                                import_saved_readonly_e67(w, &source).map_err(|_| e)
                            }
                            Err(e) => Err(e),
                        },
                    )
                } else {
                    Err("unsupported saved chunk version".into())
                };
                match &result {
                    Ok(handle) => self.visible.push(VisibleContainer {
                        handle: *handle,
                        key: Some(key),
                    }),
                    Err(e) => {
                        self.status = format!("{}: {e}", source.type_name);
                        log::warn!("inventory container {key:?} rejected: {e}");
                    }
                }
                self.cached.insert(
                    key,
                    CachedContainer {
                        source,
                        result,
                        native_baseline,
                    },
                );
            }
            if self.readonly_fallback {
                let floor_id = if let Some(fh) = self.floor_handle {
                    fh
                } else {
                    let fh = player.inventory.with_world_rng(
                        &scripts,
                        sandbox,
                        clock,
                        multiplier,
                        rng,
                        |w| {
                            let c = w.new_container("floor", 50);
                            w.containers[c].explored = true;
                            Ok(c)
                        },
                    )?;
                    self.floor_handle = Some(fh);
                    fh
                };
                for floor_item in scene.reachable_floor_items(square) {
                    if !self.loaded_floor_keys.insert(floor_item.key) {
                        continue;
                    }
                    let version = chunk_version(scene, floor_item.key.square);
                    if version != Some(WORLD_VERSION) {
                        continue;
                    }
                    let _ = player.inventory.with_world_rng(
                        &scripts,
                        sandbox,
                        clock,
                        multiplier,
                        rng,
                        |w| {
                            let mut stage = stage_world(w);
                            let mut sb = ByteBuffer::wrap(&floor_item.raw_item);
                            if stage.load_item(&mut sb, WORLD_VERSION)?.is_none() {
                                return Ok(());
                            }
                            rollback_append(w, |w| {
                                let mut b = ByteBuffer::wrap(&floor_item.raw_item);
                                if let Some(id) = w.load_item(&mut b, WORLD_VERSION)? {
                                    w.add_item(floor_id, id)?;
                                    w.add_to_process_items(id);
                                }
                                Ok(())
                            })
                        },
                    );
                }
            }
        }
        self.other_index = previous
            .and_then(|p| self.visible.iter().position(|v| *v == p))
            .unwrap_or(0);
        if previous != self.visible.get(self.other_index).copied()
            && self.selected_column == InventoryColumn::Other
        {
            self.selected_row = 0;
        }
        self.clamp_selection(player);
        Ok(())
    }

    /// Export only changed admitted containers, including those no longer resident.
    pub fn native_container_edits(
        &self,
        w: &World<'_>,
    ) -> Result<Vec<NativeContainerEdit>, String> {
        if self.pending_transfer.is_some() {
            return Err("inventory transfer pending".into());
        }
        let mut edits = Vec::new();
        for cached in self.cached.values() {
            let Ok(c) = cached.result else { continue };
            let baseline = cached
                .native_baseline
                .as_ref()
                .ok_or("missing native container baseline")?
                .as_ref()
                .map_err(Clone::clone)?;
            let mut native = ByteBufferWriter::new();
            w.container_save(c, &mut native)?;
            if native.bytes() == baseline.as_slice() {
                continue;
            }
            validate_container(w, c, None)?;
            let mut stage = stage_world(w);
            let mut source = cached.source.clone();
            source.raw = native.bytes().to_vec();
            let count = check_raw(&stage, &source)?;
            let restored = load_saved(&mut stage, &source, count)?;
            validate_container(&stage, restored, None)?;
            let mut roundtrip = ByteBufferWriter::new();
            stage.container_save(restored, &mut roundtrip)?;
            if roundtrip.bytes() != native.bytes() {
                return Err("changed container native roundtrip mismatch".into());
            }
            edits.push(NativeContainerEdit {
                source: cached.source.clone(),
                replacement: source.raw,
            });
        }
        Ok(edits)
    }

    pub fn cycle_container(&mut self, step: i32) {
        if !self.visible.is_empty() {
            self.other_index = (self.other_index as i64 + i64::from(step))
                .rem_euclid(self.visible.len() as i64) as usize;
            if self.selected_column == InventoryColumn::Other {
                self.selected_row = 0;
            }
        }
    }

    pub fn select_column(&mut self, column: InventoryColumn) {
        if self.selected_column != column {
            self.selected_column = column;
            self.selected_row = 0;
        }
    }

    fn selected_handle(&self, player: &LocalPlayer) -> Option<ContainerId> {
        match self.selected_column {
            InventoryColumn::Player => Some(player.inventory.root),
            InventoryColumn::Other => self.visible.get(self.other_index).map(|v| v.handle),
        }
    }

    /// Resident external containers previously validated by refresh. The Lua UI
    /// may select an existing handle, but cannot manufacture an accessible one.
    pub fn accessible_handles(&self) -> Vec<ContainerId> {
        self.visible.iter().map(|v| v.handle).collect()
    }

    /// Follow only owned key rings from the specified resident roots.
    fn reachable_handles(&self, player: &LocalPlayer, roots: Vec<ContainerId>) -> Vec<ContainerId> {
        use zomboid_engine::zombie::inventory::runtime::item::Kind;
        let mut pending = roots;
        let mut seen = HashSet::new();
        while let Some(c) = pending.pop() {
            let Some(container) = player.inventory.containers().get(c) else {
                continue;
            };
            if !seen.insert(c) {
                continue;
            }
            for &id in &container.items {
                let Some(item) = player.inventory.items().get(id) else {
                    continue;
                };
                if item.container != Some(c) {
                    continue;
                }
                if let Kind::KeyRing {
                    container: Some(inner),
                    ..
                }
                | Kind::Bag {
                    container: Some(inner),
                    ..
                } = item.kind
                {
                    pending.push(inner);
                }
            }
        }
        let mut handles: Vec<_> = seen.into_iter().collect();
        handles.sort_unstable();
        handles
    }

    fn transfer_handles(&self, player: &LocalPlayer) -> Vec<ContainerId> {
        let mut roots = self.accessible_handles();
        roots.push(player.inventory.root);
        if let Some(fh) = self.floor_handle {
            roots.push(fh);
        }
        self.reachable_handles(player, roots)
    }

    /// Read-only projection for Java/Lua-facing InventoryItem and ItemContainer
    /// handles. All mutations remain on the persistent runtime arena.
    /// Explicit opt-in demo only: actual installed shelf-stable food scripts.
    pub fn seed_equipment_demo(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        rng: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        player
            .inventory
            .with_world_rng(&scripts, sandbox, clock, multiplier, rng, |w| {
                for name in ["Base.Hammer", "Base.Crowbar", "Base.Plank"] {
                    w.add_item_type(root, name)?
                        .ok_or_else(|| format!("missing equipment demo item {name}"))?;
                }
                {
                    let name = "Base.Glasses_Aviators";
                    player_inventory::add_clothing_item_type(w, root, name)?
                        .ok_or_else(|| format!("missing clothing demo item {name}"))?;
                }
                Ok(())
            })
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn complete_equipment(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        group: &zomboid_engine::zombie::characters::worn_items::body_locations::BodyLocationGroup,
        item: ItemId,
        action: zomboid_engine::zombie::lua::inventory_ui::EquipmentAction,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::{
            characters::player_equipment::{wearable_location, HandEquip},
            lua::inventory_ui::EquipmentAction as A,
        };
        if player.is_dead() || player.asleep {
            return Err("equipment requires a living awake player".into());
        }
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        player
            .inventory
            .with_equipment_world(&scripts, sandbox, clock, multiplier, |w, e| {
                // Unequip remains available for recovery; no new generic E67
                // equipment can enter the player through a stale Lua action.
                if !matches!(action, A::Unequip) {
                    validate_desktop_item_class(
                        w.items.get(item).ok_or("unknown equipment item")?,
                    )?;
                }
                match action {
                    A::Primary | A::Secondary | A::Both => {
                        e.equip_action(
                            w,
                            root,
                            group,
                            item,
                            match action {
                                A::Primary => HandEquip::Primary,
                                A::Secondary => HandEquip::Secondary,
                                _ => HandEquip::Both,
                            },
                        )?;
                    }
                    A::Wear => {
                        let loc = wearable_location(w, item)?;
                        e.set_worn(w, root, group, &loc, Some(item), true)?;
                    }
                    A::Unequip => {
                        e.unequip_action(w, root, group, item)?;
                    }
                }
                Ok(())
            })
    }

    pub fn equipment_movement(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        _sandbox: &SandboxOptions,
        _clock: &GameTime,
        _multiplier: f64,
    ) -> Result<
        (
            zomboid_engine::zombie::characters::player_equipment::EquipmentMovement,
            zomboid_engine::zombie::characters::player_equipment::EquipmentWeaponType,
        ),
        String,
    > {
        // Every inventory mutation already reconciles equipment and refreshes
        // carried weight. The movement query only reads the live arena and
        // its installed item scripts, not the expensive name/registry maps.
        let scripts = &scene
            .state
            .as_ref()
            .ok_or("missing engine world")?
            .world
            .scripts
            .items;
        let inv = &player.inventory;
        let e = inv.equipment();
        for id in e
            .primary()
            .into_iter()
            .chain(e.secondary())
            .chain(e.worn().iter().map(|entry| entry.item))
        {
            validate_desktop_item_class(inv.items().get(id).ok_or("unknown equipped item")?)?;
        }
        Ok((
            e.movement_modifiers_for_items(scripts, inv.items(), &player.traits)?,
            e.weapon_type_for_items(scripts, inv.items())?,
        ))
    }

    pub fn seed_food_demo(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        rng: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        player
            .inventory
            .with_world_rng(&scripts, sandbox, clock, multiplier, rng, |w| {
                for name in ["Base.Chocolate", "Base.Crisps", "Base.GranolaBar"] {
                    player_inventory::add_food_item_type(w, root, name)?
                        .ok_or_else(|| format!("missing food demo item {name}"))?;
                }
                Ok(())
            })
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn consume_food(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        item: ItemId,
        portion: f32,
    ) -> Result<zomboid_engine::zombie::characters::player_consumption::ConsumptionOutcome, String>
    {
        use zomboid_engine::zombie::characters::player_consumption::consume_food;
        if player.is_dead() || player.asleep {
            return Err("food action requires a living awake player".into());
        }
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        let (stats, nutrition, body) = (
            &mut player.stats,
            &mut player.nutrition,
            &mut player.body_damage,
        );
        player
            .inventory
            .with_world(&scripts, sandbox, clock, multiplier, |w| {
                consume_food(w, root, item, stats, nutrition, body, portion)
            })
    }

    /// Deterministic full clean-water source from the original installed scripts.
    pub fn seed_water_demo(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        rng: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        player
            .inventory
            .with_world_rng(&scripts, sandbox, clock, multiplier, rng, |w| {
                player_inventory::add_water_item_type(w, root, "Base.CanteenMilitaryFull")?
                    .ok_or("missing water demo item Base.CanteenMilitaryFull")?;
                Ok(())
            })
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn drink_water(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        item: ItemId,
        portion: f32,
    ) -> Result<zomboid_engine::zombie::inventory::runtime::FluidConsume, String> {
        if player.is_dead() || player.asleep {
            return Err("drink action requires a living awake player".into());
        }
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        let (stats, nutrition, body) = (
            &mut player.stats,
            &mut player.nutrition,
            &mut player.body_damage,
        );
        player
            .inventory
            .with_world(&scripts, sandbox, clock, multiplier, |w| {
                zomboid_engine::zombie::characters::player_drink::validate_water_item(w, item)?;
                zomboid_engine::zombie::characters::player_drink::drink_water(
                    w, root, item, stats, nutrition, body, portion,
                )
            })
    }

    /// IsoGameCharacter.autoDrink, for the standing local player.
    pub fn auto_drink(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::characters::stats::CharacterStat;
        // Climbing/knocked-down and grapple animations are excluded by the
        // controlled controller's validation. Other original exclusions are
        // checked explicitly; the AutoDrink Lua hook is not modelled here.
        if player.is_dead()
            || player.asleep
            || player.grappling
            || player.on_floor
            || player.falling
            || player.aiming
            || player.stats.get(CharacterStat::Thirst) <= 0.1
            || !player.inventory.items().iter().any(|it| {
                it.container == Some(player.inventory.root)
                    && it.fluid.as_ref().is_some_and(|f| !f.is_empty())
            })
        {
            return Ok(());
        }
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        let (stats, nutrition, body) = (
            &mut player.stats,
            &mut player.nutrition,
            &mut player.body_damage,
        );
        player
            .inventory
            .with_world(&scripts, sandbox, clock, multiplier, |w| {
                zomboid_engine::zombie::characters::player_drink::auto_drink_water(
                    w, root, stats, nutrition, body,
                )?;
                Ok(())
            })
    }

    /// ISBaseTimedAction.adjustMaxTime: inputs shared by inventory and
    /// adjacent construction actions, derived from the live player.
    pub fn timing(
        player: &LocalPlayer,
        sandbox: &SandboxOptions,
    ) -> Result<zomboid_engine::zombie::lua::inventory_ui::InventoryTiming, String> {
        use zomboid_engine::zombie::{
            characters::body_damage::body_part_type, lua::inventory_ui::InventoryTiming,
            scripting::objects::moodle_type::MoodleType,
        };
        let has_trait = |name| player.has_trait(name);
        let severity = sandbox
            .get_int("InjurySeverity")
            .ok_or("missing InjurySeverity")?;
        // ISBaseTimedAction.adjustMaxTime and Thermoregulator.getTimedActionTimeModifier.
        let hand_pain = player
            .body_damage
            .body_parts
            .iter()
            .take(4)
            .map(|part| part.get_pain(severity))
            .sum();
        let mut time_modifier = 1.0f32;
        if let Some(thermo) = &player.body_damage.thermoregulator {
            for (&index, node) in &thermo.nodes {
                let mut skin = 0.0f32;
                if node.skin_celcius < 33.0 {
                    skin = 1.0 - (node.skin_celcius - 20.0) / 13.0;
                    skin *= skin;
                }
                let penalty = 0.25 * skin * body_part_type::get_skin_surface(index);
                match index {
                    0 | 1 => time_modifier += 0.3 * penalty,
                    2 | 3 => time_modifier += 0.15 * penalty,
                    4 | 5 => time_modifier += 0.1 * penalty,
                    _ => {}
                }
            }
        }
        Ok(InventoryTiming {
            dextrous: has_trait("Dextrous"),
            all_thumbs: has_trait("AllThumbs"),
            unhappy: player.moodles.get_moodle_level(MoodleType::Unhappy),
            drunk: player.moodles.get_moodle_level(MoodleType::Drunk),
            hand_pain,
            time_modifier,
        })
    }

    pub fn lua_snapshot(
        &self,
        scene: &Scene,
        player: &mut LocalPlayer,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
    ) -> Result<zomboid_engine::zombie::lua::inventory_ui::InventorySnapshot, String> {
        use zomboid_engine::zombie::{
            characters::{
                player_consumption::{validate_food_action_item, validate_food_item},
                player_drink::validate_water_item,
                stats::CharacterStat,
            },
            inventory::runtime::item::Kind,
            lua::inventory_ui::{
                InventoryBodyPart, InventoryContainer, InventoryContext, InventoryFluid,
                InventoryFood, InventoryItem, InventoryItemContext, InventoryLiterature,
                InventorySnapshot,
            },
            scripting::{
                item::Value,
                objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
            },
        };
        let scripts = self.scripts(scene)?;
        let root = player.inventory.root;
        let accessible = self
            .transfer_handles(player)
            .into_iter()
            .filter(|&c| c != root && Some(c) != self.floor_handle)
            .collect();
        let mut handles = vec![root];
        // Java ItemContainer references survive leaving interaction range.
        // Project live resident arena contents, not stale cached item copies.
        handles.extend(self.demo_handle);
        handles.extend(self.floor_handle);
        handles.extend(
            self.cached
                .values()
                .filter_map(|c| c.result.as_ref().ok().copied()),
        );
        handles.sort_unstable();
        handles.dedup();
        let handles = self.reachable_handles(player, handles);
        let traits = &player.traits;
        let square = player.current_square;
        let position = Some([
            player.base.moving.x,
            player.base.moving.y,
            player.base.moving.z,
        ]);
        let max_weight = player.max_weight;
        let perk_levels = player.xp.perk_list.iter().cloned().collect();
        let has_trait = |name| ResourceLocation::of(name).is_ok_and(|id| traits.get(&id));
        let timed = Self::timing(player, sandbox)?;
        let context = InventoryContext {
            primary_hand: player.inventory.equipment().primary(),
            secondary_hand: player.inventory.equipment().secondary(),
            worn: player
                .inventory
                .equipment()
                .worn()
                .iter()
                .map(|w| (w.location.to_string(), w.item))
                .collect(),
            body_parts: player
                .body_damage
                .body_parts
                .iter()
                .map(|part| InventoryBodyPart {
                    scratched: part.scratched,
                    deep_wounded: part.deep_wounded,
                    bitten: part.bitten,
                    stitched: part.stitched,
                    bleeding: part.bleeding,
                    bandaged: part.bandaged,
                    burnt: part.burn_time > 0.0,
                    fracture_time: part.fracture_time,
                    splint_factor: part.splint_factor,
                })
                .collect(),
            illiterate: has_trait("Illiterate"),
            inventive: has_trait("Inventive") || has_trait("InventiveProf"),
            disorganized: has_trait("Disorganized"),
            food_eaten: player.moodles.get_moodle_level(MoodleType::FoodEaten),
            thirst: player.stats.get(CharacterStat::Thirst),
            aiming: player.aiming,
            // IsoPlayer.tooDarkToRead uses per-player square light, which
            // is not available in the current renderer/world projection.
            too_dark_to_read: None,
        };
        player.inventory.with_equipment_world(&scripts, sandbox, clock, multiplier, |w,e| {
            let mut containers = Vec::new();
            let mut items = Vec::new();
            for handle in handles {
                let c = w.containers.get(handle).ok_or("missing inventory container")?;
                containers.push(InventoryContainer {
                    handle, type_name: c.type_name.clone(), capacity: c.capacity,
                    effective_capacity: player_inventory::effective_capacity(w, root, handle, traits)?,
                    weight: e.capacity_weight(w,root,handle)?, contents_weight:w.container_contents_weight(handle), items: c.items.clone(),
                    only_accept_category: c.only_accept_category.clone(),
                });
                for &id in &c.items {
                    let it = w.items.get(id).ok_or("missing live inventory item")?;
                    let script = w.scripts.item(it.script);
                    let desktop_class_supported=validate_desktop_item_class(it).is_ok();
                    let string = |key| match script.get(key) { Some(Value::Str(s)) => s.clone(), _ => None };
                    items.push(InventoryItem {
                        handle: id, id: it.id, full_type: it.full_type.clone(), name: it.name.clone(),
                        category: w.category(id).into(), display_category: string("displayCategory"),
                        icon: {
                            let raw = script.unported.iter().find(|(key, _)| key == "icon").map(|(_, v)| v.as_str());
                            let indexed = script.unported.iter().find(|(key, _)| key == "iconsfortexture").and_then(|(_, v)| {
                                let index = it.model_index.max(0) as usize;
                                v.split(';').nth(index).map(str::trim)
                            });
                            indexed.or(raw).map(|name| format!("Item_{name}"))
                        }, weight: w.unequipped_weight(id), actual_weight: w.actual_weight(id),
                        base_weight: w.weight(id), condition: it.condition,
                        condition_max: it.condition_max, favorite: it.favorite,
                        literature: it.item_type == ItemType::Literature,
                        window_tool: desktop_class_supported && matches!(it.kind,Kind::WindowTool),
                        key_id: if let Kind::Key { key_id, .. } = it.kind { Some(key_id) } else { None },
                        key_ring: if let Kind::KeyRing { container, .. }|Kind::Bag { container, .. } = it.kind { container } else { None },
                        key_is_padlock: matches!(it.kind, Kind::Key { padlock: true, .. }),
                        key_is_digital_padlock: matches!(it.kind, Kind::Key { digital_padlock: true, .. }),
                        hand_equip_eligible: desktop_class_supported && zomboid_engine::zombie::characters::player_equipment::validate_hand_item(w,root,id).is_ok(),
                        wear_location: if desktop_class_supported {zomboid_engine::zombie::characters::player_equipment::wearable_location(w,id).ok().map(|loc|loc.to_string())}else{None},
                        clothing_wetness:it.clothing().map(|c|c.wetness),
                        clothing_world_render:it.clothing().is_some_and(|c|string("worldStaticModel").is_some_and(|n|!n.is_empty())|| (c.asset.attach_bone.as_deref().is_some_and(|n|n.eq_ignore_ascii_case("Bip01_Head"))&&c.body_location.to_string()=="base:eyes")),
                        tool_head: it.tool_head.as_ref().map(|h| (h.condition,h.max,h.times_repaired)),
                        broken_glass: if let Kind::BrokenGlass(variant) = it.kind { Some(variant) } else { None },
                        fluid: it.fluid.as_ref().map(|f| InventoryFluid {
                            capacity: f.capacity(), amount: f.amount(), raw_amount: f.raw_amount(),
                            filled_ratio: f.filled_ratio(),
                            fluid_type: f.fluid_type().map(|t| t.name().to_owned()),
                            container_name: f.container_name.clone().unwrap_or_else(|| "FluidContainer".into()),
                            custom_drink_sound: f.custom_drink_sound.clone().unwrap_or_else(|| "DrinkingFromGeneric".into()),
                            eligible: validate_water_item(w, id).is_ok(),
                            can_player_empty: script.fluid.as_ref().is_some_and(|s| s.can_empty),
                            eat_type: string("eatType"), custom_context_menu: string("customContextMenu"),
                            opening_recipe: string("openingRecipe"),
                            fluid_mask: script.unported.iter().rev().find(|(k,_)| k == "iconfluidmask").map(|(_,v)| format!("Item_{v}")),
                            color_mask: string("iconColorMask").map(|v| format!("Item_{v}")),
                        }),
                        food: match &it.kind {
                            Kind::Food(f) => Some(InventoryFood {
                                base_hunger: f.base_hunger, hung_change: f.hung_change,
                                hunger_change: w.food_hunger_change(id), thirst_change: w.food_thirst_change(id),
                                unhappy_change: w.food_unhappy_change(id), boredom_change: w.food_boredom_change(id),
                                endurance_change: w.food_endurance_change(id), stress_change: w.food_stress_change(id),
                                fatigue_change: it.fatigue_change, heat: f.heat, age: it.age,
                                cooking_time: it.cooking_time, minutes_to_cook: it.minutes_to_cook, minutes_to_burn: it.minutes_to_burn,
                                calories: f.calories, carbohydrates: f.carbohydrates, proteins: f.proteins, lipids: f.lipids,
                                current_uses_float: w.current_uses_float(id), frozen: f.frozen, tainted: f.is_tainted,
                                cooked: it.cooked, burnt: it.burnt, cookable: it.is_cookable,
                                rotten: w.food_is_rotten(id), fresh: w.food_is_fresh(id), dangerous_uncooked: f.dangerous_uncooked,
                                good_hot: f.good_hot, bad_cold: f.bad_cold,
                                ordinary: validate_food_item(w, id).is_ok(), eligible: validate_food_action_item(w, id).is_ok(), eat_type: string("eatType"),
                                packaged: f.packaged,
                                nutritionist: has_trait("Nutritionist") || has_trait("Nutritionist2"),
                                label_illiterate: context.illiterate,
                                label_too_dark: context.too_dark_to_read,
                                custom_eat_sound: string("customEatSound"), custom_context_menu: string("customContextMenu"),
                                opening_recipe: string("openingRecipe"), herbalist_type: f.herbalist_type.clone(),
                                eat_time: match script.get("eatTime") { Some(Value::I32(v)) => *v, _ => 0 },
                                require_in_hand_or_inventory: script.unported.iter().rev().find(|(key,_)| key == "requireinhandorinventory")
                                    .map(|(_,v)| v.split_terminator('/').map(str::to_owned).collect()),
                            }),
                            _ => None,
                        },
                        literature_data: match &it.kind {
                            Kind::Literature(book) => Some(InventoryLiterature {
                                skill_trained: book.skill_trained.clone(),
                                lvl_skill_trained: book.lvl_skill_trained,
                                num_levels_trained: book.num_levels_trained,
                                number_of_pages: book.number_of_pages,
                                // This LocalPlayer has not restored or read literature.
                                tooltip_read_pages: Some(0),
                                // Literature.getLearnedRecipes -> Item.getLearnedRecipes;
                                // Item.DoParam splits the original LearnedRecipes by ';'.
                                learned_recipes: book.learned_recipes.clone().or_else(|| {
                                    script.unported.iter().find(|(key, _)| key == "learnedrecipes")
                                        .map(|(_, value)| value.split_terminator(';').map(|s| s.trim().to_owned()).collect())
                                }),
                            }),
                            _ => None,
                        },
                        hidden: matches!(script.get("hidden"), Some(Value::Bool(true))),
                        mod_data_custom_name: it.mod_data.as_ref().and_then(|data| data.entries.iter().find_map(|(k,v)| {
                            match (k,v) {
                                (LuaValue::String(key), LuaValue::String(value)) if key == "customName" => Some(value.clone()),
                                _ => None,
                            }
                        })),
                        tags: LiveItem::tags_of(script).iter().map(ToString::to_string).collect(),
                        context: InventoryItemContext {
                            can_be_activated: it.can_be_activated,
                            max_ammo: it.max_ammo,
                            replace_on_use: it.replace_on_use.clone(),
                            can_be_write: matches!(&it.kind, Kind::Literature(book) if book.can_be_write),
                            model_index: it.model_index,
                            current_uses_float: w.current_uses_float(id),
                        },
                    });
                }
            }
            Ok(InventorySnapshot { player: root, floor: self.floor_handle, containers, accessible, items, square, position, max_weight, perk_levels, timed, context })
        })
    }

    /// Resolve a Lua transfer request by exact arena identity, never by item
    /// name, row index from another frame, or user-supplied coordinates.
    pub fn select_transfer_handle(
        &mut self,
        player: &LocalPlayer,
        item: ItemId,
        destination: ContainerId,
    ) -> Result<(), String> {
        self.pending_transfer = None;
        if !self.readonly_fallback {
            validate_desktop_item_class(
                player
                    .inventory
                    .items()
                    .get(item)
                    .ok_or("unknown transfer item")?,
            )?;
        }
        let source = player
            .inventory
            .items()
            .get(item)
            .and_then(|it| it.container)
            .ok_or("inventory item no longer has a source")?;
        let reachable = self.transfer_handles(player);
        if !reachable.contains(&source) || !reachable.contains(&destination) {
            return Err("Lua transfer container is not accessible".into());
        }
        player
            .inventory
            .containers()
            .get(source)
            .and_then(|c| c.items.iter().position(|&id| id == item))
            .ok_or("Lua transfer item is not in its source")?;
        self.pending_transfer = Some((item, source, destination));
        Ok(())
    }

    fn selected_len(&self, player: &LocalPlayer) -> usize {
        self.selected_handle(player)
            .and_then(|id| player.inventory.containers().get(id))
            .map_or(0, |c| c.items.len())
    }

    fn clamp_selection(&mut self, player: &LocalPlayer) {
        self.selected_row = self
            .selected_row
            .min(self.selected_len(player).saturating_sub(1));
    }

    pub fn move_selection(&mut self, step: i32, player: &LocalPlayer) {
        let max = self.selected_len(player).saturating_sub(1);
        self.selected_row =
            (self.selected_row as i64 + i64::from(step)).clamp(0, max as i64) as usize;
    }

    /// Transfer the exact selected object, revalidating the square and the
    /// source fingerprint before use. Never transfer a cached hidden container.
    pub fn transfer_selected(
        &mut self,
        scene: &Scene,
        player: &mut LocalPlayer,
        rng: &mut RandAbstract<Random>,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
    ) -> Result<TransferOutcome, String> {
        if let Some((item, src, dest)) = self.pending_transfer.take() {
            self.refresh(scene, player, rng, sandbox, clock, multiplier)?;
            let reachable = self.transfer_handles(player);
            if !reachable.contains(&src)
                || !reachable.contains(&dest)
                || !player
                    .inventory
                    .items()
                    .get(item)
                    .is_some_and(|it| it.container == Some(src))
                || !player
                    .inventory
                    .containers()
                    .get(src)
                    .is_some_and(|c| c.items.contains(&item))
            {
                self.status = "Selection no longer accessible".into();
                return Ok(TransferOutcome::Rejected);
            }
            let scripts = self.scripts(scene)?;
            let root = player.inventory.root;
            let traits = &player.traits;
            let strict_class = !self.readonly_fallback;
            let allow_floor = self.readonly_fallback
                && (Some(src) == self.floor_handle || Some(dest) == self.floor_handle);
            let outcome = player.inventory.with_equipment_world_rng(
                &scripts,
                sandbox,
                clock,
                multiplier,
                rng,
                |w, e| {
                    if strict_class {
                        validate_desktop_item_class(
                            w.items.get(item).ok_or("unknown transfer item")?,
                        )?;
                    }
                    if allow_floor {
                        e.transfer_item_with_floor(w, root, src, dest, item, traits)
                    } else {
                        e.transfer_item(w, root, src, dest, item, traits)
                    }
                },
            )?;
            self.clamp_selection(player);
            return Ok(outcome);
        }
        let previous = self.visible.get(self.other_index).copied();
        let source_handle = self.selected_handle(player);
        let selected = source_handle
            .and_then(|c| player.inventory.containers().get(c))
            .and_then(|c| c.items.get(self.selected_row))
            .copied();
        self.refresh(scene, player, rng, sandbox, clock, multiplier)?;
        let Some(other) = self.visible.get(self.other_index).copied() else {
            self.status = "No accessible container".into();
            return Ok(TransferOutcome::Rejected);
        };
        if previous != Some(other) || selected.is_none() {
            self.status = "Selection no longer accessible".into();
            return Ok(TransferOutcome::Rejected);
        }
        let root = player.inventory.root;
        let (src, dest) = match self.selected_column {
            InventoryColumn::Player => (root, other.handle),
            InventoryColumn::Other => (other.handle, root),
        };
        let scripts = self.scripts(scene)?;
        let traits = &player.traits;
        let item = selected.unwrap();
        let strict_class = !self.readonly_fallback;
        let outcome = player.inventory.with_equipment_world_rng(
            &scripts,
            sandbox,
            clock,
            multiplier,
            rng,
            |w, e| {
                if strict_class {
                    validate_desktop_item_class(w.items.get(item).ok_or("unknown transfer item")?)?;
                }
                e.transfer_item(w, root, src, dest, item, traits)
            },
        )?;
        self.status = match outcome {
            TransferOutcome::Moved => "Transferred (session only)",
            TransferOutcome::AlreadyTransferred => "Already transferred",
            TransferOutcome::MissingSource => "Item no longer in source",
            TransferOutcome::FavoriteProtected => "Favorite item protected",
            TransferOutcome::Rejected => "Transfer rejected (capacity or permission)",
        }
        .into();
        self.clamp_selection(player);
        Ok(outcome)
    }

    /// Drop one non-equipped, non-favorite item from player `root` onto the live
    /// session `"floor"` (`Ground`) container (read-only sessions only).
    pub fn drop_one_to_floor(
        &mut self,
        scene: &Scene,
        player: &mut LocalPlayer,
        rng: &mut RandAbstract<Random>,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
    ) -> Result<TransferOutcome, String> {
        if !self.readonly_fallback {
            return Err("floor drop requires readonly_fallback".into());
        }
        self.refresh(scene, player, rng, sandbox, clock, multiplier)?;
        let Some(floor_id) = self.floor_handle else {
            return Ok(TransferOutcome::Rejected);
        };
        let root = player.inventory.root;
        let item = player.inventory.containers().get(root).and_then(|c| {
            c.items.iter().copied().find(|&id| {
                !player.inventory.equipment().is_equipped(id)
                    && player
                        .inventory
                        .items()
                        .get(id)
                        .is_some_and(|it| !it.favorite && it.container == Some(root))
            })
        });
        let Some(item) = item else {
            return Ok(TransferOutcome::Rejected);
        };
        let scripts = self.scripts(scene)?;
        let traits = &player.traits;
        player.inventory.with_equipment_world_rng(
            &scripts,
            sandbox,
            clock,
            multiplier,
            rng,
            |w, e| e.transfer_item_with_floor(w, root, root, floor_id, item, traits),
        )
    }

    fn collect_craft_refs(&self, scene: &Scene, player: &LocalPlayer) -> (Vec<ContainerId>, Vec<ItemId>, Vec<zomboid_engine::zombie::entity::components::crafting::recipe::craft_recipe_runner::CraftItemRef>){
        use zomboid_engine::zombie::entity::components::crafting::recipe::craft_recipe_runner::CraftItemRef;
        let mut containers = vec![player.inventory.root];
        for v in &self.visible {
            if !containers.contains(&v.handle) {
                containers.push(v.handle);
            }
        }
        if let Some(f) = self.floor_handle {
            if !containers.contains(&f) {
                containers.push(f);
            }
        }
        let mut item_ids = Vec::new();
        let mut refs = Vec::new();
        let Some(state) = scene.state.as_ref() else {
            return (containers, item_ids, refs);
        };
        let scripts = &state.world.scripts;
        for (ci, &cid) in containers.iter().enumerate() {
            let Some(c) = player.inventory.containers().get(cid) else {
                continue;
            };
            for (ii, &id) in c.items.iter().enumerate() {
                if cid == player.inventory.root && player.inventory.equipment().is_equipped(id) {
                    continue;
                }
                let Some(it) = player.inventory.items().get(id) else {
                    continue;
                };
                if it.favorite {
                    continue;
                }
                let tags = scripts
                    .items
                    .iter()
                    .find(|s| s.full_name().eq_ignore_ascii_case(&it.full_type))
                    .map(|s| s.tags.iter().map(|t| t.to_string()).collect())
                    .unwrap_or_default();
                item_ids.push(id);
                refs.push(CraftItemRef {
                    container_idx: ci,
                    item_idx: ii,
                    full_type: it.full_type.clone(),
                    tags,
                    category: it.category().to_ascii_lowercase(),
                });
            }
        }
        (containers, item_ids, refs)
    }

    /// Lists names of B42 `CraftRecipe`s from `ScriptManager::craft_recipes` that
    /// can currently be performed with items in the player's inventory and reachable containers.
    pub fn available_craft_recipes(&self, scene: &Scene, player: &LocalPlayer) -> Vec<String> {
        use zomboid_engine::zombie::entity::components::crafting::recipe::craft_recipe_runner;
        let Some(state) = scene.state.as_ref() else {
            return Vec::new();
        };
        let (_, _, refs) = self.collect_craft_refs(scene, player);
        let recipes = &state.world.scripts.craft_recipes;
        craft_recipe_runner::available_recipes(recipes, &refs, &[])
            .into_iter()
            .map(|(idx, _)| recipes[idx].script_object_name.clone())
            .collect()
    }

    /// Executes a real B42 `CraftRecipe` in read-only sessions: consumes input items,
    /// creates output items via `World::create_item_for_load` into the player's root inventory,
    /// and updates `status`. Returns `(recipe_name, consumed_types, created_types)`.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn perform_craft_recipe(
        &mut self,
        scene: &Scene,
        player: &mut LocalPlayer,
        rng: &mut RandAbstract<Random>,
        sandbox: &SandboxOptions,
        clock: &GameTime,
        multiplier: f64,
        recipe_query: Option<&str>,
    ) -> Result<Option<CraftOutcome>, String> {
        use zomboid_engine::zombie::entity::components::crafting::recipe::craft_recipe_runner;
        if !self.readonly_fallback {
            return Err("B42 crafting requires readonly_fallback".into());
        }
        self.refresh(scene, player, rng, sandbox, clock, multiplier)?;
        let Some(state) = scene.state.as_ref() else {
            return Ok(None);
        };
        let (containers, item_ids, refs) = self.collect_craft_refs(scene, player);
        let recipes = &state.world.scripts.craft_recipes;
        let avail = craft_recipe_runner::available_recipes(recipes, &refs, &[]);
        if avail.is_empty() {
            self.status = "No B42 craft recipes available".into();
            return Ok(None);
        }
        let chosen = match recipe_query {
            Some(q) if !q.is_empty() && !q.eq_ignore_ascii_case("first") => {
                let q_lc = q.to_ascii_lowercase();
                avail.into_iter().find(|(idx, _)| {
                    recipes[*idx].script_object_name.eq_ignore_ascii_case(q)
                        || recipes[*idx]
                            .name
                            .as_deref()
                            .is_some_and(|n| n.eq_ignore_ascii_case(q))
                        || recipes[*idx]
                            .script_object_name
                            .to_ascii_lowercase()
                            .contains(&q_lc)
                })
            }
            _ => avail.into_iter().next(),
        };
        let Some((ridx, plan)) = chosen else {
            self.status = format!("Craft recipe not available: {}", recipe_query.unwrap_or(""));
            return Ok(None);
        };
        let recipe_name = recipes[ridx].script_object_name.clone();
        let consumed_targets: Vec<(ContainerId, ItemId, String)> = plan
            .consumed_items
            .iter()
            .map(|&ri| {
                (
                    containers[refs[ri].container_idx],
                    item_ids[ri],
                    refs[ri].full_type.clone(),
                )
            })
            .collect();
        let outputs = plan.outputs.clone();
        let root = player.inventory.root;
        let scripts = self.scripts(scene)?;
        let mut created = Vec::new();
        player.inventory.with_equipment_world_rng(
            &scripts,
            sandbox,
            clock,
            multiplier,
            rng,
            |w, _| {
                for &(cid, item_id, _) in &consumed_targets {
                    w.remove_item(cid, item_id)?;
                }
                for (full_type, count) in &outputs {
                    for _ in 0..*count {
                        if let Some(new_id) = w.create_item_for_load(full_type)? {
                            w.add_item(root, new_id)?;
                            created.push(full_type.clone());
                        }
                    }
                }
                Ok(())
            },
        )?;
        let consumed: Vec<String> = consumed_targets.into_iter().map(|(_, _, t)| t).collect();
        self.status = format!("Crafted {recipe_name} -> {}", created.join(", "));
        self.clamp_selection(player);
        Ok(Some((recipe_name, consumed, created)))
    }

    pub fn rows(&self, player: &LocalPlayer) -> InventoryRows {
        let rows = |c: ContainerId| {
            player
                .inventory
                .containers()
                .get(c)
                .into_iter()
                .flat_map(|c| &c.items)
                .filter_map(|&handle| {
                    let it = player.inventory.items().get(handle)?;
                    Some(InventoryRow {
                        name: it.name.clone(),
                        favorite: it.favorite,
                    })
                })
                .collect::<Vec<_>>()
        };
        let other = self.visible.get(self.other_index);
        InventoryRows {
            player: rows(player.inventory.root),
            other: other.map_or_else(Vec::new, |c| rows(c.handle)),
            other_name: other
                .and_then(|c| player.inventory.containers().get(c.handle))
                .map(|c| {
                    if self.demo {
                        "Demo crate".into()
                    } else {
                        c.type_name.clone()
                    }
                }),
            selected_column: self.selected_column,
            selected_row: self.selected_row,
            carry_weight: player.inventory.current_carry_weight().unwrap_or(f32::NAN),
            max_weight: player.max_weight,
            other_index: self.other_index,
            other_count: self.visible.len(),
        }
    }

    pub fn lines(&self, player: &LocalPlayer) -> Vec<String> {
        let rows = self.rows(player);
        let mut lines = vec![format!(
            "Inventory  {:.2}/{}  [session only]",
            rows.carry_weight, rows.max_weight
        )];
        let headings = [
            (InventoryColumn::Player, "Player".to_string(), &rows.player),
            (
                InventoryColumn::Other,
                format!(
                    "{} ({}/{})",
                    rows.other_name.as_deref().unwrap_or("No container"),
                    if rows.other_count == 0 {
                        0
                    } else {
                        rows.other_index + 1
                    },
                    rows.other_count
                ),
                &rows.other,
            ),
        ];
        for (column, title, items) in headings {
            lines.push(format!(
                "{} {title}",
                if rows.selected_column == column {
                    ">"
                } else {
                    " "
                }
            ));
            if items.is_empty() {
                lines.push("  (empty)".into());
            }
            // Keep the selected item on screen even for larger containers.
            let start = if rows.selected_column == column {
                rows.selected_row.saturating_sub(5)
            } else {
                0
            };
            for (i, item) in items.iter().enumerate().skip(start).take(8) {
                let selected = rows.selected_column == column && rows.selected_row == i;
                lines.push(format!(
                    "{}{} {}",
                    if selected { ">" } else { " " },
                    if item.favorite { "*" } else { " " },
                    item.name
                ));
            }
        }
        lines.push("Arrows: select   Tab: container".into());
        lines.push("Enter: transfer   Esc: close".into());
        if !self.status.is_empty() {
            lines.push(self.status.clone());
        }
        lines
    }
}

/// The version the containers and floor items of a square's chunk are in: the file's for a chunk read from the save, the
/// current one for a chunk this session made. `None` when the chunk is not loaded.
fn chunk_version(scene: &Scene, square: (i32, i32, i32)) -> Option<i32> {
    let at = (square.0.div_euclid(8), square.1.div_euclid(8));
    let mut chunks = scene.state.as_ref()?.chunks.iter();
    let chunk = chunks.find(|c| (c.wx, c.wy) == at)?;
    Some(
        chunk
            .save
            .as_ref()
            .map_or(WORLD_VERSION, |s| s.world_version),
    )
}

/// A throwaway copy of the caller's generator state. Rejected imports never
/// reach the real RNG. On success the actual runtime load runs once in the
/// live arena with the real generator, preserving its original draw counter.
fn stage_world<'a>(w: &World<'a>) -> World<'a> {
    let mut stage = World::new(
        w.scripts,
        w.sandbox.clone(),
        f64::from(w.equipped_multiplier),
        0,
    );
    stage.rand = RandAbstract::new(w.rand.rand.clone());
    stage.game_time = w.game_time.clone();
    stage
}

/// Only append operations are allowed here. Rejected loads cannot leave
/// invisible item handles, orphan processing entries or empty containers.
fn rollback_append<R>(
    w: &mut World<'_>,
    f: impl FnOnce(&mut World<'_>) -> Result<R, String>,
) -> Result<R, String> {
    let (ni, nc) = (w.items.len(), w.containers.len());
    let (process, remove) = (w.process_items.clone(), w.process_items_remove.clone());
    let result = f(w);
    if result.is_err() {
        w.items.truncate(ni);
        w.containers.truncate(nc);
        w.process_items = process;
        w.process_items_remove = remove;
    }
    result
}

fn make_demo(w: &mut World<'_>) -> Result<ContainerId, String> {
    let c = w.new_container("crate", 20);
    w.containers[c].explored = true;
    for name in ["Base.NailsBox"; 6].into_iter().chain([
        "Base.Bandage",
        "Base.BandageDirty",
        "Base.BookAiming1",
    ]) {
        if w.scripts.registry_id(name) < 0 {
            return Err(format!("unregistered demo item {name}"));
        }
        player_inventory::add_normal_item_type(w, c, name)?
            .ok_or_else(|| format!("missing demo item {name}"))?;
    }
    Ok(c)
}

/// Check framing, registry and class before runtime load. CompressIdenticalItems
/// uses a short group count, int repetition count, one length-prefixed item and
/// the remaining IDs. No large repetition allocation from a malformed count.
fn check_raw(w: &World<'_>, source: &SavedWorldContainer) -> Result<usize, String> {
    let mut b = ByteBuffer::wrap(&source.raw);
    if read_string(&mut b)? != source.type_name || b.get()? == 0 {
        return Err("saved container metadata mismatch".into());
    }
    let groups = b.get_short()?;
    if groups < 0 {
        return Err("invalid compressed group count".into());
    }
    let mut total = 0usize;
    for _ in 0..groups {
        let count = b.get_int()?;
        let len = b.get_int()?;
        if count <= 0 || len < 8 {
            return Err("invalid saved item framing".into());
        }
        let payload = b.get_bytes(len as usize)?;
        let mut item = ByteBuffer::wrap(payload);
        let registry = item.get_short()?;
        let full = w
            .scripts
            .registry_type(registry)
            .ok_or("unknown saved registry ID")?;
        let script = w
            .scripts
            .find_item(full)
            .ok_or("missing saved item script")?;
        if w.scripts.registry_id(full) != registry
            || w.scripts.is_obsolete(script)
            || !(matches!(
                w.script_class(script)?,
                ItemType::Normal | ItemType::Literature | ItemType::Food | ItemType::Key
            ) || (w.script_class(script)? == ItemType::Container
                && zomboid_engine::zombie::inventory::runtime::item::is_key_ring_script(
                    w.scripts.item(script),
                )))
            || (w.scripts.item(script).has_components()
                && !(w.script_class(script)? == ItemType::Key
                    && zomboid_engine::zombie::inventory::runtime::world::key_origin_attributes(
                        w.scripts.item(script),
                    )?
                    .is_some()))
        {
            return Err(format!("unsupported saved item {full}"));
        }
        let count = count as usize;
        total = total
            .checked_add(count)
            .ok_or("saved item count overflow")?;
        let tail = (count - 1)
            .checked_mul(4)
            .ok_or("saved item count overflow")?;
        b.get_bytes(tail)?;
    }
    b.get()?;
    if b.get_int()? != source.capacity || b.remaining() != 0 {
        return Err("saved capacity or length mismatch".into());
    }
    Ok(total)
}

fn container_subtree(w: &World<'_>, root: ContainerId) -> Result<HashSet<ItemId>, String> {
    use zomboid_engine::zombie::inventory::runtime::item::Kind;
    let mut items = HashSet::new();
    let mut containers = HashSet::new();
    let mut pending = vec![root];
    while let Some(c) = pending.pop() {
        if !containers.insert(c) {
            return Err("shared or cyclic inventory container".into());
        }
        let container = w.containers.get(c).ok_or("missing nested container")?;
        for &id in &container.items {
            let item = w.items.get(id).ok_or("missing nested item")?;
            if !items.insert(id) || item.container != Some(c) {
                return Err("invalid nested item ownership".into());
            }
            if let Kind::KeyRing {
                container: Some(inner),
                ..
            }
            | Kind::Bag {
                container: Some(inner),
                ..
            } = item.kind
            {
                pending.push(inner);
            }
        }
    }
    Ok(items)
}

fn validate_container(
    w: &World<'_>,
    c: ContainerId,
    existing: Option<&World<'_>>,
) -> Result<(), String> {
    use zomboid_engine::zombie::inventory::runtime::item::Kind;
    let subtree = container_subtree(w, c)?;
    let mut ids = HashSet::new();
    if let Some(existing) = existing {
        ids.extend(existing.items.iter().map(|it| it.id));
    } else {
        ids.extend(
            w.items
                .iter()
                .enumerate()
                .filter(|(id, _)| !subtree.contains(id))
                .map(|(_, it)| it.id),
        );
    }
    for &id in &subtree {
        let item = &w.items[id];
        // InstanceItem copies defaultModData and Tooltip from the actual script.
        // These are ordinary factory metadata, not arbitrary saved Lua state.
        let defaults =
            LiveItem::instance(item.script, w.scripts.item(item.script), item.item_type)?;
        if !(matches!(
            item.item_type,
            ItemType::Normal | ItemType::Literature | ItemType::Food | ItemType::Key
        ) || matches!(
            item.kind,
            Kind::KeyRing {
                container: Some(_),
                ..
            } | Kind::Bag {
                container: Some(_),
                ..
            }
        )) || item.fluid.is_some()
            || item.registry_id < 0
            || item.attached_slot >= 0
            || item.attached_slot_type.is_some()
            || item.attached_to_model.is_some()
            || item.activated
            || item.is_wet
            || item.byte_data.is_some()
            || item.mod_data.as_ref().is_some_and(|table| {
                table.entries.iter().any(|(key, value)| {
                    // InventoryItem.load calls setCustomName even for false (Java
                    // 2065,3256-3259); that writes the current name into modData.
                    // An empty factory table is also ordinary (hasModData:429).
                    !matches!((key, value), (LuaValue::String(k), LuaValue::String(v))
                    if k == "customName" && v == &item.name)
                        && !defaults
                            .mod_data
                            .as_ref()
                            .is_some_and(|t| t.entries.iter().any(|(k, v)| k == key && v == value))
                })
            })
            || !item.extra_items.is_empty()
            || matches!(
                item.type_name.as_str(),
                "CandleLit" | "Lantern_HurricaneLit"
            )
        {
            return Err(format!("unsupported saved item state: {}", item.full_type));
        }
        let owner = item.container.ok_or("unowned saved item")?;
        // ItemContainer.load restores existing contents without invoking the
        // Lua insertion predicate. Ownership and cycles are checked above;
        // new transfers still use the ordinary container admission rules.
        if item.item_type == ItemType::Food {
            if matches!(
                w.containers[owner].type_name.as_str(),
                "fridge" | "freezer" | "microwave" | "stove"
            ) {
                return Err("not ported: food in a temperature-controlled container".into());
            }
            zomboid_engine::zombie::characters::player_consumption::validate_food_item(w, id)?;
        }
        if !ids.insert(item.id) {
            return Err(format!("duplicate saved item ID {}", item.id));
        }
    }
    player_inventory::carry_weight(w, c)?;
    Ok(())
}

fn load_saved(
    w: &mut World<'_>,
    source: &SavedWorldContainer,
    count: usize,
) -> Result<ContainerId, String> {
    let item_start = w.items.len();
    let c = w.new_container(&source.type_name, source.capacity);
    let mut b = ByteBuffer::wrap(&source.raw);
    let saved = w.container_load(c, &mut b, WORLD_VERSION)?;
    if b.remaining() != 0
        || saved.len() != count
        || saved.iter().any(Option::is_none)
        || w.containers[c].items.len() != count
        || !w.containers[c].explored
        || w.containers[c].type_name != source.type_name
        || w.containers[c].capacity != source.capacity
    {
        return Err("incomplete saved container import".into());
    }
    let subtree = container_subtree(w, c)?;
    if subtree.len() != w.items.len() - item_start || subtree.iter().any(|&i| i < item_start) {
        return Err("incomplete nested inventory import".into());
    }
    Ok(c)
}

fn import_saved(w: &mut World<'_>, source: &SavedWorldContainer) -> Result<ContainerId, String> {
    let count = check_raw(w, source)?;
    let mut staged = stage_world(w);
    let c = load_saved(&mut staged, source, count)?;
    validate_container(&staged, c, Some(w))?;
    rollback_append(w, |w| {
        let c = load_saved(w, source, count)?;
        validate_container(w, c, None)?;
        // Register loaded live items in this session's process list, just as
        // when the original adds the loaded object to the world.
        let mut items: Vec<_> = container_subtree(w, c)?.into_iter().collect();
        items.sort_unstable();
        for id in items {
            w.add_to_process_items(id);
        }
        Ok(c)
    })
}

/// Read-only per-group E67 world-container loader used only when `--native-export`
/// is absent. Probes each `CompressIdenticalItems` group on a staged world so
/// containers holding `Clothing`, `Drainable`, `Weapon`, `AlarmClock`, `Map`,
/// `Moveable`, etc. populate PR #5's original Lua `ISInventoryPage` Loot pane.
fn import_saved_readonly_e67(
    w: &mut World<'_>,
    source: &SavedWorldContainer,
) -> Result<ContainerId, String> {
    let raw = &source.raw;
    let mut b = ByteBuffer::wrap(raw);
    if read_string(&mut b)? != source.type_name || b.get()? == 0 {
        return Err("saved container metadata mismatch".into());
    }
    let head_end = b.position();
    let group_count = b.get_short()?;
    if group_count < 0 {
        return Err("invalid compressed group count".into());
    }
    let mut group_slices: Vec<&[u8]> = Vec::with_capacity(group_count as usize);
    for _ in 0..group_count {
        let g_start = b.position();
        let repeat = b.get_int()?;
        let len = b.get_int()?;
        if repeat <= 0 || len < 8 {
            return Err("invalid saved item framing".into());
        }
        b.get_bytes(len as usize)?;
        let tail = (repeat as usize - 1)
            .checked_mul(4)
            .ok_or("saved item count overflow")?;
        b.get_bytes(tail)?;
        group_slices.push(&raw[g_start..b.position()]);
    }
    let tail_start = b.position();
    b.get()?; // hasBeenLooted
    if b.get_int()? != source.capacity || b.remaining() != 0 {
        return Err("saved capacity or length mismatch".into());
    }
    let head = &raw[..head_end];
    let tail = &raw[tail_start..];

    let mut passing: Vec<&[u8]> = Vec::new();
    for g in group_slices {
        let mut single = ByteBufferWriter::new();
        single.put_bytes(head);
        single.put_short(1);
        single.put_bytes(g);
        single.put_bytes(tail);
        let mut stage = stage_world(w);
        let c = stage.new_container(&source.type_name, source.capacity);
        let mut sb = ByteBuffer::wrap(single.bytes());
        if stage.container_load(c, &mut sb, WORLD_VERSION).is_ok() && sb.remaining() == 0 {
            passing.push(g);
        }
    }

    let mut combined = ByteBufferWriter::new();
    combined.put_bytes(head);
    combined.put_short(i16::try_from(passing.len()).map_err(|_| "too many container groups")?);
    for g in passing {
        combined.put_bytes(g);
    }
    combined.put_bytes(tail);

    rollback_append(w, |w| {
        let c = w.new_container(&source.type_name, source.capacity);
        let mut cb = ByteBuffer::wrap(combined.bytes());
        w.container_load(c, &mut cb, WORLD_VERSION)?;
        let mut items: Vec<_> = container_subtree(w, c)?.into_iter().collect();
        items.sort_unstable();
        for id in items {
            w.add_to_process_items(id);
        }
        Ok(c)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::{
        java_nio::ByteBufferWriter,
        zombie::scripting::{
            item::{Item, Value},
            script_manager::{ScriptManager, ScriptModule},
        },
    };

    fn fixture_manager() -> ScriptManager {
        let mut manager = ScriptManager::default();
        manager.module_list.push(ScriptModule {
            name: "Base".into(),
            ..Default::default()
        });
        let mut item = Item::new("Base", "TestNormal");
        item.set("displayName", Value::Str(Some("Test Normal".into())));
        manager.item_parse_order.push(item.full_name());
        manager.items.push(item);
        manager
    }

    #[test]
    fn e67_generic_items_are_not_desktop_equipment() {
        use zomboid_engine::zombie::inventory::runtime::item::Kind;
        // Direct InstanceItem fixtures exercise the actual merged runtime
        // variants without needing a game installation or a GPU.
        let clothing = Item::new("Base", "GenericShirt");
        let generic = LiveItem::instance(0, &clothing, ItemType::Clothing).unwrap();
        assert!(matches!(generic.kind, Kind::GeneralClothing(_)));
        assert!(generic.is_clothing());
        assert!(validate_desktop_item_class(&generic).is_err());
        let rifle = Item::new("Base", "GenericRifle");
        let generic = LiveItem::instance(0, &rifle, ItemType::Weapon).unwrap();
        assert!(matches!(generic.kind, Kind::HandWeapon(_)));
        assert!(validate_desktop_item_class(&generic).is_err());
        let hammer = Item::new("Base", "Hammer");
        let stock = LiveItem::instance(0, &hammer, ItemType::Weapon).unwrap();
        assert!(matches!(stock.kind, Kind::WindowTool));
        assert!(validate_desktop_item_class(&stock).is_ok());
        let mut eyewear = Item::new("Base", "Glasses_Aviators");
        eyewear
            .unported
            .push(("bodylocation".into(), "base:eyes".into()));
        let stock = LiveItem::instance(0, &eyewear, ItemType::Clothing).unwrap();
        assert!(matches!(stock.kind, Kind::Clothing(_)));
        assert!(validate_desktop_item_class(&stock).is_ok());
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts (PZ_ROOT)"]
    fn installed_key_ring_import_transfer_and_duplicate_identity() {
        use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
        use zomboid_engine::zombie::inventory::runtime::item::Kind;
        let root_path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&root_path).expect("installed scripts");
        let scripts = Scripts::new(&manager);
        let sandbox = SandboxOptions::default();
        let mut saved = World::new(&scripts, sandbox.clone(), 1.0, 17);
        let chest = saved.new_container("crate", 20);
        saved.containers[chest].explored = true;
        let ring = saved.create_item("Base.KeyRing").unwrap().unwrap();
        let Kind::KeyRing {
            container: Some(inner),
            ..
        } = saved.items[ring].kind
        else {
            panic!("installed ring class");
        };
        let key = saved.create_item("Base.Key1").unwrap().unwrap();
        let wrong_key = saved.create_item("Base.Key1").unwrap().unwrap();
        for (item, expected) in [(key, 7341), (wrong_key, 7342)] {
            let Kind::Key { ref mut key_id, .. } = saved.items[item].kind else {
                panic!("installed key class");
            };
            *key_id = expected;
            assert!(saved.is_item_allowed(inner, item));
            assert_eq!(saved.add_item(inner, item).unwrap(), item);
        }
        assert_eq!(saved.add_item(chest, ring).unwrap(), ring);
        let nested = saved.create_item("Base.KeyRing").unwrap().unwrap();
        let Kind::KeyRing {
            container: Some(nested_inner),
            ..
        } = saved.items[nested].kind
        else {
            panic!("nested ring class");
        };
        let nested_key = saved.create_item("Base.Key1").unwrap().unwrap();
        let Kind::Key { ref mut key_id, .. } = saved.items[nested_key].kind else {
            panic!("nested key class");
        };
        *key_id = 7344;
        saved.add_item(nested_inner, nested_key).unwrap();
        // Existing serialized contents can precede current insertion rules.
        // Java load directly restores these entries, even if the ring predicate
        // would reject a new ring-to-ring transfer.
        saved.containers[inner].items.push(nested);
        saved.items[nested].container = Some(inner);
        let ring_id = saved.items[ring].id;
        let key_ids = [saved.items[key].id, saved.items[wrong_key].id];
        let source_for = |w: &World<'_>| {
            let mut bytes = ByteBufferWriter::new();
            w.container_save(chest, &mut bytes).unwrap();
            SavedWorldContainer {
                key: WorldContainerKey {
                    square: (4, 8, 0),
                    object_ordinal: 2,
                    container_ordinal: 0,
                },
                type_name: "crate".into(),
                capacity: 20,
                raw: bytes.bytes().to_vec(),
                square_identity: Vec::new(),
            }
        };
        let source = source_for(&saved);
        let mut player = player_inventory::PlayerInventory::new(91);
        let root = player.root;
        player.with_world(&scripts, &sandbox, &GameTime::default(), 1.0, |w| {
            let imported = import_saved(w, &source)?;
            let ring = w.containers[imported].items[0];
            assert_eq!(w.items[ring].id, ring_id);
            let Kind::KeyRing { container: Some(inner), .. } = w.items[ring].kind else { panic!("restored ring"); };
            let children = w.containers[inner].items.clone();
            assert_eq!(children.len(), 3);
            for (i, &child) in children[..2].iter().enumerate() {
                assert_eq!(w.items[child].id, key_ids[i]);
                assert_eq!(w.items[child].container, Some(inner));
                assert!(matches!(w.items[child].kind, Kind::Key { key_id, .. } if key_id == 7341 + i as i32));
            }
            let Kind::KeyRing { container: Some(nested_inner), .. } = w.items[children[2]].kind else { panic!("restored nested ring"); };
            assert_eq!(w.items[children[2]].container, Some(inner));
            let nested_key = w.containers[nested_inner].items[0];
            assert!(matches!(w.items[nested_key].kind, Kind::Key { key_id:7344,.. }));
            assert_eq!(player_inventory::transfer_item(w, root, imported, root, ring, &CharacterTraits::default())?, TransferOutcome::Moved);
            assert_eq!(w.containers[inner].items, children);
            let before = (w.items.len(), w.containers.len(), w.rand.id(), w.rand.rand.clone());
            assert!(import_saved(w, &source).is_err());
            assert_eq!((w.items.len(), w.containers.len(), w.rand.id(), w.rand.rand.clone()), before);
            Ok(())
        }).unwrap();
        assert_eq!(player.key_ids(), vec![7341, 7342, 7344]);
        assert!(!player.key_ids().contains(&7343));
        // Different outer item ID must not conceal a duplicate nested identity.
        saved.items[ring].id = ring_id.wrapping_add(1);
        let duplicate_child = source_for(&saved);
        player
            .with_world(&scripts, &sandbox, &GameTime::default(), 1.0, |w| {
                let before = (
                    w.items.len(),
                    w.containers.len(),
                    w.rand.id(),
                    w.rand.rand.clone(),
                );
                assert!(import_saved(w, &duplicate_child).is_err());
                assert_eq!(
                    (
                        w.items.len(),
                        w.containers.len(),
                        w.rand.id(),
                        w.rand.rand.clone()
                    ),
                    before
                );
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn valid_import_keeps_identity_and_duplicate_rejection_is_transactional() {
        let manager = fixture_manager();
        let scripts = Scripts::new(&manager);
        let mut saved = World::new(&scripts, SandboxOptions::default(), 1.0, 17);
        let c = saved.new_container("crate", 20);
        saved.containers[c].explored = true;
        let item = player_inventory::add_normal_item_type(&mut saved, c, "Base.TestNormal")
            .unwrap()
            .unwrap();
        let original_id = saved.items[item].id;
        let registry = saved.items[item].registry_id;
        let mut bytes = ByteBufferWriter::new();
        saved.container_save(c, &mut bytes).unwrap();
        let source = SavedWorldContainer {
            key: WorldContainerKey {
                square: (4, 8, 0),
                object_ordinal: 2,
                container_ordinal: 0,
            },
            type_name: "crate".into(),
            capacity: 20,
            raw: bytes.bytes().to_vec(),
            square_identity: Vec::new(),
        };
        let mut live = World::new(&scripts, SandboxOptions::default(), 1.0, 91);
        let imported = import_saved(&mut live, &source).unwrap();
        let id = live.containers[imported].items[0];
        assert_eq!(live.items[id].id, original_id);
        assert_eq!(live.items[id].registry_id, registry);
        assert_eq!(live.items[id].container, Some(imported));
        assert_eq!(
            live.items[id].mod_data.as_ref().unwrap().entries,
            vec![(
                LuaValue::String("customName".into()),
                LuaValue::String(live.items[id].name.clone())
            )]
        );
        assert_eq!(live.process_items, vec![id]);
        let before = (
            live.items.len(),
            live.containers.len(),
            live.rand.id(),
            live.rand.rand.clone(),
        );
        assert!(import_saved(&mut live, &source).is_err());
        assert_eq!(
            (
                live.items.len(),
                live.containers.len(),
                live.rand.id(),
                live.rand.rand.clone()
            ),
            before
        );
        let mut bad = source;
        bad.raw.pop();
        assert!(import_saved(&mut live, &bad).is_err());
        assert_eq!(
            (
                live.items.len(),
                live.containers.len(),
                live.rand.id(),
                live.rand.rand.clone()
            ),
            before
        );
    }
}
