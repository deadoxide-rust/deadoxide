//! Live Normal/Literature and scoped shelf-stable Food inventory, with
//! stable ordinary equipment references into the same arena.
//! ItemContainer and InventoryItem remain the runtime arena's objects, never
//! converted to/from the save DTO by this module.
use super::player_equipment::PlayerEquipment;
use super::traits::character_traits::CharacterTraits;
use crate::java::Random;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::game_time::GameTime;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::floating_point_correction;
use crate::zombie::inventory::runtime::{Container, ContainerId, ItemId, LiveItem, Scripts, World};
use crate::zombie::iso::lighting_lights::LightItem;
use crate::zombie::sandbox_options::SandboxOptions;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// Persistent arena for one local player's inventory and ordinary external
/// containers. Runtime script lookups are borrowed for each operation; no
/// self-reference, re-creation of items, or new random seed per operation.
/// Caller must keep the same script registry/index for the arena's lifetime.
#[derive(Clone)]
pub struct PlayerInventory {
    pub root: ContainerId,
    rand: RandAbstract<Random>,
    // OutfitRNG is thread-local in Java; keep one sequence for this persistent arena.
    outfit_rng: OutfitRng,
    items: Vec<LiveItem>,
    containers: Vec<Container>,
    process_items: Vec<ItemId>,
    process_items_remove: Vec<ItemId>,
    equipment: PlayerEquipment,
    // Derived once after every arena operation, not a second item store.
    // Movement/body ticks do not need to rebuild the script registry.
    carry_weight_cache: Result<f32, String>,
}

impl PlayerInventory {
    pub fn new(seed: i64) -> Self {
        Self::with_rand(RandAbstract::new(Random::new(seed)))
    }

    pub fn with_rand(rand: RandAbstract<Random>) -> Self {
        // IsoGameCharacter:550,827; ItemContainer:91,100,149.
        let inventory = Container {
            type_name: "none".into(),
            id: -1,
            capacity: 50,
            items: Vec::new(),
            explored: true,
            has_been_looted: false,
            custom_temperature: 0.0,
            only_accept_category: None,
            age_factor: 1.0,
            cooking_factor: 1.0,
            containing_item: None,
        };
        Self {
            root: 0,
            rand,
            outfit_rng: OutfitRng::default(),
            items: Vec::new(),
            containers: vec![inventory],
            process_items: Vec::new(),
            process_items_remove: Vec::new(),
            equipment: PlayerEquipment::default(),
            carry_weight_cache: Ok(0.0),
        }
    }

    pub fn items(&self) -> &[LiveItem] {
        &self.items
    }

    /// IsoPlayer.getActiveLightItem: the secondary hand item, then the primary, if it emits light. PLACEHOLDER: the
    /// `AttachedItems` loop that follows (a torch on the belt) is not ported (the attached items' order is not kept).
    pub fn active_light_item(&self) -> Option<ItemId> {
        [self.equipment.secondary(), self.equipment.primary()]
            .into_iter()
            .flatten()
            .find(|&id| self.items.get(id).is_some_and(LiveItem::is_emitting_light))
    }

    /// IsoGameCharacter.getActiveLightItems: both hands' items that emit light, once each. PLACEHOLDER: no `AttachedItems`,
    /// as in [`Self::active_light_item`].
    pub fn active_light_items(&self) -> Vec<LightItem> {
        let (second, first) = (self.equipment.secondary(), self.equipment.primary());
        [second, first.filter(|_| first != second)]
            .into_iter()
            .flatten()
            .filter_map(|id| self.items.get(id))
            .filter(|it| it.is_emitting_light())
            .map(|it| LightItem {
                distance: it.light_distance,
                strength: it.light_strength,
                cone: it.torch_cone,
                dot: it.torch_dot,
            })
            .collect()
    }

    /// IsoPlayer.getTorchStrength of the local, non-animal player: the active light item's `lightStrength`, else 0.
    pub fn torch_strength(&self) -> f32 {
        self.active_light_item()
            .and_then(|id| self.items.get(id))
            .map_or(0.0, |it| it.light_strength)
    }
    pub fn containers(&self) -> &[Container] {
        &self.containers
    }
    /// InventoryItem.damageCheck for the actual equipped melee item.
    /// All three original rolls are independent and ordered: blade, head,
    /// then the item's ordinary condition. No inventory identities change.
    #[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
    pub fn melee_damage_check(
        &mut self,
        id: ItemId,
        native_id: i32,
        script: &crate::zombie::scripting::item::Item,
        maintenance: i32,
        weapon_level: i32,
        multiplier: f32,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        use crate::zombie::inventory::item_picker_roll::{
            script_complex, script_float, script_int, script_str,
        };
        let it = self
            .items
            .get_mut(id)
            .ok_or("missing equipped melee item")?;
        if self.equipment.primary() != Some(id)
            || it.id != native_id
            || it.container != Some(self.root)
            || it.full_type != script.full_name()
        {
            return Err("melee wear item changed".into());
        }
        let has_break_hook =
            script_str(script, "onBreak").is_some() || script_complex(script, "onbreak").is_some();
        // Merely declaring OnBreak must not exclude a stock Hammer. The
        // hook is called only when the condition becomes zero. Stage the
        // rolls so an unported actual break never publishes partial wear.
        let mut staged = it.clone();
        let original = it;
        let it = &mut staged;
        let skill = maintenance + weapon_level / 2;
        let chance = script_int(script, "conditionLowerChance") as f32;
        let multiplier = multiplier.max(0.0);
        if it.sharpness.is_some()
            && rand.next_bool(2 * (chance * (multiplier / 2.0) + (skill / 2) as f32) as i32)
        {
            let max = it
                .tool_head
                .as_ref()
                .map_or(it.condition as f32 / it.condition_max as f32, |h| {
                    h.condition as f32 / h.max as f32
                });
            let sharpness = it.sharpness.unwrap().min(max);
            if sharpness <= 0.0 {
                if let Some(h) = it.tool_head.as_mut() {
                    h.condition = (h.condition - 1).max(0);
                    if h.condition == 0 {
                        it.set_condition_no_sound(0);
                    }
                } else {
                    it.set_condition_no_sound(it.condition - 1);
                }
                it.sharpness = Some(0.0);
            } else {
                it.sharpness = Some((sharpness - 1.0 / it.condition_max as f32).clamp(0.0, 1.0));
            }
        }
        if it.tool_head.is_some()
            && rand.next_bool(
                ((chance * script_float(script, "headConditionLowerChanceMultiplier")) as i32
                    as f32
                    * multiplier
                    + skill as f32) as i32,
            )
        {
            let h = it.tool_head.as_mut().unwrap();
            h.condition = (h.condition - 1).max(0);
            if h.condition == 0 {
                it.set_condition_no_sound(0);
            }
        }
        if rand.next_bool((chance * multiplier + skill as f32) as i32) {
            it.set_condition_no_sound(it.condition - 1);
        }
        if it.broken && has_break_hook {
            return Err(format!(
                "unported OnBreak transition for {}",
                script.full_name()
            ));
        }
        *original = staged;
        Ok(())
    }

    /// ItemContainer.haveThisKeyId searches direct Key instances and only
    /// key-ring InventoryContainers, not arbitrary bags in the inventory.
    pub fn key_ids(&self) -> Vec<i32> {
        fn collect(
            inv: &PlayerInventory,
            c: ContainerId,
            seen: &mut std::collections::HashSet<ContainerId>,
            out: &mut Vec<i32>,
        ) {
            if !seen.insert(c) {
                return;
            }
            let Some(container) = inv.containers.get(c) else {
                return;
            };
            for &id in &container.items {
                let Some(item) = inv.items.get(id) else {
                    continue;
                };
                if item.container != Some(c) {
                    continue;
                }
                use crate::zombie::inventory::runtime::item::Kind;
                match item.kind {
                    Kind::Key { key_id, .. } => out.push(key_id),
                    Kind::KeyRing {
                        container: Some(inner),
                        ..
                    } => collect(inv, inner, seen, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        collect(self, self.root, &mut Default::default(), &mut out);
        out
    }
    pub fn random_draws(&self) -> i32 {
        self.rand.id()
    }
    pub fn equipment(&self) -> &PlayerEquipment {
        &self.equipment
    }
    /// Last measured root getInventoryWeight. The arena is exposed read-only
    /// except through with_world, which refreshes this after every operation.
    pub fn current_carry_weight(&self) -> Result<f32, String> {
        self.carry_weight_cache.clone()
    }

    /// Borrow current world facts for runtime factory and container operations.
    /// All arena mutations and RNG draws survive even an operation returning Err.
    /// Only Normal/Literature and validated shelf-stable Food items and ordinary containers are supported by the scoped helpers
    /// below. The callback must not replace or reorder arena entries or change
    /// scripts; these indices are object identities. Like World, this is not a
    /// panic-recovery boundary.
    pub fn with_world<'a, R>(
        &mut self,
        scripts: &'a Scripts<'a>,
        sandbox: &SandboxOptions,
        game_time: &GameTime,
        equipped_multiplier: f64,
        f: impl FnOnce(&mut World<'a>) -> Result<R, String>,
    ) -> Result<R, String> {
        self.with_equipment_world(
            scripts,
            sandbox,
            game_time,
            equipped_multiplier,
            |world, _| f(world),
        )
    }

    /// Borrow the live inventory and its equipment together. The equipment
    /// refers only to root-owned arena entries; removed references are
    /// reconciled even if the operation returns Err.
    pub fn with_equipment_world<'a, R>(
        &mut self,
        scripts: &'a Scripts<'a>,
        sandbox: &SandboxOptions,
        game_time: &GameTime,
        equipped_multiplier: f64,
        f: impl FnOnce(&mut World<'a>, &mut PlayerEquipment) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut world = World {
            scripts,
            rand: std::mem::replace(&mut self.rand, RandAbstract::new(Random::new(0))),
            outfit_rng: std::mem::take(&mut self.outfit_rng),
            session: false,
            game_time: game_time.clone(),
            sandbox: sandbox.clone(),
            poisonous_berry: None,
            poisonous_mushroom: None,
            equipped_multiplier: equipped_multiplier as f32,
            items: std::mem::take(&mut self.items),
            containers: std::mem::take(&mut self.containers),
            process_items: std::mem::take(&mut self.process_items),
            process_items_remove: std::mem::take(&mut self.process_items_remove),
        };
        let result = f(&mut world, &mut self.equipment);
        self.equipment.reconcile(&mut world, self.root);
        self.carry_weight_cache = self.equipment.carry_weight(&world, self.root);
        self.rand = world.rand;
        self.outfit_rng = world.outfit_rng;
        self.items = world.items;
        self.containers = world.containers;
        self.process_items = world.process_items;
        self.process_items_remove = world.process_items_remove;
        result
    }

    /// Use the caller's existing Rand stream for factory draws, preserving it
    /// across calls (and on Err). The private stream is unaffected.
    pub fn with_world_rng<'a, R>(
        &mut self,
        scripts: &'a Scripts<'a>,
        sandbox: &SandboxOptions,
        game_time: &GameTime,
        equipped_multiplier: f64,
        rand: &mut RandAbstract<Random>,
        f: impl FnOnce(&mut World<'a>) -> Result<R, String>,
    ) -> Result<R, String> {
        std::mem::swap(&mut self.rand, rand);
        let result = self.with_world(scripts, sandbox, game_time, equipped_multiplier, f);
        std::mem::swap(&mut self.rand, rand);
        result
    }

    /// Equipment-aware variant using the caller's existing random stream.
    pub fn with_equipment_world_rng<'a, R>(
        &mut self,
        scripts: &'a Scripts<'a>,
        sandbox: &SandboxOptions,
        game_time: &GameTime,
        equipped_multiplier: f64,
        rand: &mut RandAbstract<Random>,
        f: impl FnOnce(&mut World<'a>, &mut PlayerEquipment) -> Result<R, String>,
    ) -> Result<R, String> {
        std::mem::swap(&mut self.rand, rand);
        let result = self.with_equipment_world(scripts, sandbox, game_time, equipped_multiplier, f);
        std::mem::swap(&mut self.rand, rand);
        result
    }

    /// Character inventory weight including its equipment discount.
    /// Script context is necessary for ammo weight.
    pub fn carry_weight<'a>(
        &mut self,
        scripts: &'a Scripts<'a>,
        sandbox: &SandboxOptions,
        game_time: &GameTime,
        equipped_multiplier: f64,
    ) -> Result<f32, String> {
        let root = self.root;
        self.with_equipment_world(scripts, sandbox, game_time, equipped_multiplier, |w, e| {
            e.carry_weight(w, root)
        })
    }
}

fn unsupported(message: &str) -> String {
    format!("not ported: {message}")
}

fn ordinary_container<'w>(world: &'w World<'_>, id: ContainerId) -> Result<&'w Container, String> {
    let c = world
        .containers
        .get(id)
        .ok_or_else(|| "unknown container handle".to_owned())?;
    // These types require special paths, equipment, world or network context.
    if matches!(c.type_name.as_str(), "TradeUI" | "stonefurnace") {
        return Err(unsupported("special transfer container"));
    }
    Ok(c)
}

pub(super) fn supported_item<'w>(world: &'w World<'_>, id: ItemId) -> Result<&'w LiveItem, String> {
    let item = world
        .items
        .get(id)
        .ok_or_else(|| "unknown item handle".to_owned())?;
    if item.mirror.is_some() {
        return Ok(item);
    }
    if item.item_type == ItemType::Food {
        super::player_consumption::validate_food_item(world, id)?;
        return Ok(item);
    }
    if item.fluid.is_some() {
        validate_live_water_container(world, id)?;
        return Ok(item);
    }
    if !(matches!(
        item.item_type,
        ItemType::Normal | ItemType::Literature | ItemType::Key
    ) || (item.item_type == ItemType::Clothing
        && item.clothing().is_some()
        && crate::zombie::inventory::runtime::item::is_clean_clothing(&item.full_type))
        || (item.full_type == "Base.BlowTorch"
            && item.item_type == ItemType::Drainable
            && matches!(
                item.kind,
                crate::zombie::inventory::runtime::item::Kind::Drainable(_)
            ))
        || matches!(
            item.kind,
            crate::zombie::inventory::runtime::item::Kind::KeyRing {
                container: Some(_),
                ..
            } | crate::zombie::inventory::runtime::item::Kind::Bag {
                container: Some(_),
                ..
            }
        )
        || matches!(
            item.kind,
            crate::zombie::inventory::runtime::item::Kind::WindowTool
                | crate::zombie::inventory::runtime::item::Kind::BrokenGlass(_)
                | crate::zombie::inventory::runtime::item::Kind::GeneralClothing(_)
                | crate::zombie::inventory::runtime::item::Kind::Drainable(_)
                | crate::zombie::inventory::runtime::item::Kind::HandWeapon(_)
                | crate::zombie::inventory::runtime::item::Kind::WeaponPart(_)
                | crate::zombie::inventory::runtime::item::Kind::AlarmClock(_)
                | crate::zombie::inventory::runtime::item::Kind::AlarmClockClothing(_, _)
                | crate::zombie::inventory::runtime::item::Kind::Map(_)
                | crate::zombie::inventory::runtime::item::Kind::RuntimeKeyRing
                | crate::zombie::inventory::runtime::item::Kind::Moveable(_)
                | crate::zombie::inventory::runtime::item::Kind::Radio(_, _)
        ))
        || item.attached_slot >= 0
        || matches!(
            item.type_name.as_str(),
            "CandleLit" | "Lantern_HurricaneLit"
        )
    {
        return Err(unsupported(
            "non-normal/literature, attached or transforming inventory item",
        ));
    }
    Ok(item)
}

/// Actual runtime Clothing insertion, not a save DTO or a ComboItem.
/// The factory remains authoritative for unsupported components and visuals.
pub fn add_clothing_item_type(
    world: &mut World<'_>,
    container: ContainerId,
    full_type: &str,
) -> Result<Option<ItemId>, String> {
    if ordinary_container(world, container)?.type_name == "floor" {
        return Err(unsupported("ground clothing insertion"));
    }
    let Some(script) = world.scripts.find_item(full_type) else {
        return Ok(None);
    };
    if world.scripts.is_obsolete(script) {
        return Ok(None);
    }
    if world.script_class(script)? != ItemType::Clothing {
        return Err(unsupported("non-clothing wearable factory"));
    }
    // E67's general Clothing runtime is valid for the oracle harness, but
    // the live player's worn state currently admits only the independently
    // checked clean accessories. Reject before the factory consumes RNG.
    if !crate::zombie::inventory::runtime::item::is_clean_clothing(full_type) {
        return Err(unsupported("general clothing player admission"));
    }
    world.add_item_type(container, full_type)
}

/// Admission for a live bounded water container, including empty containers.
/// CarbonatedWater remains a distinct initial variant of WaterBottle.
pub fn validate_live_water_container(world: &World<'_>, id: ItemId) -> Result<(), String> {
    let item = world.items.get(id).ok_or("unknown fluid item handle")?;
    let script = world.scripts.item(item.script);
    let fluid = item
        .fluid
        .as_ref()
        .ok_or_else(|| unsupported("missing fluid component"))?;
    if item.item_type != ItemType::Normal
        || script.full_name() != item.full_type
        || item.attached_slot >= 0
        || item.attached_slot_type.is_some()
        || item.attached_to_model.is_some()
        || item.activated
        || item.is_wet
        || item.broken
        || !item.extra_items.is_empty()
        || item.ammo_item.is_some()
        || item.replace_on_use.is_some()
        || !fluid.raw_amount().is_finite()
        || fluid.raw_amount() > fluid.capacity()
    {
        return Err(unsupported("special fluid item state"));
    }
    crate::zombie::inventory::runtime::FluidContainer::validate_script(script)?;
    Ok(())
}

/// ItemContainer.AddItem(String): direct scripted insertion, *not* a timed
/// transfer and therefore not capacity checked (ItemContainer:538-576).
/// Factory supplies Java registry ID, random item ID, and process registration.
pub fn add_normal_item_type(
    world: &mut World<'_>,
    container: ContainerId,
    full_type: &str,
) -> Result<Option<ItemId>, String> {
    if ordinary_container(world, container)?.type_name == "floor" {
        return Err(unsupported("ground item insertion"));
    }
    if let Some(script) = world.scripts.find_item(full_type) {
        if world.scripts.is_obsolete(script) {
            return Ok(None);
        }
        if !matches!(
            world.script_class(script)?,
            ItemType::Normal | ItemType::Literature
        ) {
            return Err(unsupported("player inventory item class"));
        }
        if world.scripts.item(script).has_components() {
            return add_water_item_type(world, container, full_type);
        }
        if matches!(
            world.scripts.item(script).name.as_str(),
            "CandleLit" | "Lantern_HurricaneLit"
        ) {
            return Err(unsupported("transforming inventory item"));
        }
    }
    world.add_item_type(container, full_type)
}

/// ItemContainer.AddItem(String) for the admitted live water scripts.
/// Save import is separately guarded and does not use this path.
pub fn add_water_item_type(
    world: &mut World<'_>,
    container: ContainerId,
    full_type: &str,
) -> Result<Option<ItemId>, String> {
    if ordinary_container(world, container)?.type_name == "floor" {
        return Err(unsupported("ground fluid insertion"));
    }
    let Some(script) = world.scripts.find_item(full_type) else {
        return Ok(None);
    };
    if world.scripts.is_obsolete(script) {
        return Ok(None);
    }
    if world.script_class(script)? != ItemType::Normal {
        return Err(unsupported("fluid item class"));
    }
    crate::zombie::inventory::runtime::FluidContainer::validate_script(world.scripts.item(script))?;
    let start = world.items.len();
    let Some(id) = world.create_item(full_type)? else {
        return Ok(None);
    };
    if let Err(e) = validate_live_water_container(world, id) {
        world.items.truncate(start);
        return Err(e);
    }
    let added = world.add_item(container, id)?;
    if added != id {
        return Err("duplicate fluid factory item ID".into());
    }
    Ok(Some(id))
}

/// Factory + validated shelf-stable Food insertion. The original food
/// instance owns all nutritional values; no synthetic item definitions.
pub fn add_food_item_type(
    world: &mut World<'_>,
    container: ContainerId,
    full_type: &str,
) -> Result<Option<ItemId>, String> {
    let c = ordinary_container(world, container)?;
    if c.type_name == "floor" {
        return Err(unsupported("ground food insertion"));
    }
    let Some(script) = world.scripts.find_item(full_type) else {
        return Ok(None);
    };
    if world.scripts.is_obsolete(script) {
        return Ok(None);
    }
    if world.script_class(script)? != ItemType::Food {
        return Err(unsupported("non-Food insertion"));
    }
    let start = world.items.len();
    let Some(id) = world.create_item(full_type)? else {
        return Ok(None);
    };
    if let Err(e) = super::player_consumption::validate_food_item(world, id) {
        world.items.truncate(start);
        return Err(e);
    }
    let added = world.add_item(container, id)?;
    if added != id {
        return Err("duplicate food factory item ID".into());
    }
    Ok(Some(id))
}

/// IsoGameCharacter.getInventoryWeight:11252-11270; ItemContainer.getCapacityWeight:2256.
/// For ordinary unequipped items the exact branch is getUnequippedWeight.
/// No unlimited-carry/ghost/equipment/fake-equipped flags may be active.
pub fn carry_weight(world: &World<'_>, root: ContainerId) -> Result<f32, String> {
    let c = ordinary_container(world, root)?;
    for &item in &c.items {
        if supported_item(world, item)?.container != Some(root) {
            return Err("inconsistent item ownership".into());
        }
    }
    let weight = world.container_contents_weight(root);
    if !weight.is_finite() {
        return Err(unsupported("non-finite item weight"));
    }
    Ok(weight)
}

/// ItemContainer.getMaxWeight:2252 (the character's current maxWeight, not 50).
pub fn max_weight(
    world: &World<'_>,
    root: ContainerId,
    container: ContainerId,
    character_max_weight: i32,
) -> Result<f32, String> {
    ordinary_container(world, container)?;
    Ok(if container == root {
        character_max_weight as f32
    } else {
        world.container_max_weight(container)
    })
}

fn has_trait(traits: &CharacterTraits, name: &str) -> bool {
    ResourceLocation::of(name).is_ok_and(|id| traits.get(&id))
}

/// ItemContainer.getEffectiveCapacity:199-212. Organized/Disorganized affect
/// ordinary external containers only; the root is parented to this character.
pub fn effective_capacity(
    world: &World<'_>,
    root: ContainerId,
    container: ContainerId,
    traits: &CharacterTraits,
) -> Result<i32, String> {
    ordinary_container(world, root)?;
    ordinary_container(world, container)?;
    let capacity = world.container_capacity(container);
    Ok(
        if root == container || world.containers[container].type_name == "floor" {
            capacity
        } else if has_trait(traits, "Organized") {
            (capacity as f32 * 1.3).max((capacity + 1) as f32) as i32
        } else if has_trait(traits, "Disorganized") {
            (capacity as f32 * 0.7).max(1.0) as i32
        } else {
            capacity
        },
    )
}

/// ItemContainer.getFreeCapacity(chr):272-274.
pub fn free_capacity(
    world: &World<'_>,
    root: ContainerId,
    container: ContainerId,
    traits: &CharacterTraits,
) -> Result<f32, String> {
    Ok((effective_capacity(world, root, container, traits)? as f32
        - floating_point_correction(carry_weight(world, container)?))
    .max(0.0))
}

/// ItemContainer.hasRoomFor(chr,weight):237-269, ordinary container branch.
pub fn has_room_for_weight(
    world: &World<'_>,
    root: ContainerId,
    container: ContainerId,
    weight: f32,
    traits: &CharacterTraits,
) -> Result<bool, String> {
    if !weight.is_finite() {
        return Err(unsupported("non-finite incoming weight"));
    }
    Ok(
        floating_point_correction(carry_weight(world, container)?) + weight
            <= effective_capacity(world, root, container, traits)? as f32,
    )
}

/// ItemContainer.hasRoomFor(chr,item):214-269. With no nesting/vehicle/ground,
/// round occupied weight to hundredths before adding the incoming item weight.
pub fn has_room_for_item(
    world: &World<'_>,
    root: ContainerId,
    container: ContainerId,
    item: ItemId,
    traits: &CharacterTraits,
) -> Result<bool, String> {
    ordinary_container(world, container)?;
    supported_item(world, item)?;
    if !world.is_item_allowed(container, item) {
        return Ok(false);
    }
    has_room_for_weight(
        world,
        root,
        container,
        world.unequipped_weight(item),
        traits,
    )
}

/// Logical outcome of the completed SP transfer. No UI or animation is run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferOutcome {
    Moved,
    AlreadyTransferred,
    MissingSource,
    FavoriteProtected,
    Rejected,
}

/// ISInventoryTransferAction:isValid (11-126), transferItem (632-658) and
/// ISTransferAction:transferItem (95-102,161-184). Caller has already resolved
/// accessible, existing ordinary containers, non-consumed crafting state and
/// non-equipped items. No world parent callbacks, ground, timed UI, network,
/// nested bags or equipment state is modeled. Stable handles and Java IDs
/// identify the same object before/after movement.
pub fn transfer_item(
    world: &mut World<'_>,
    root: ContainerId,
    src: ContainerId,
    dest: ContainerId,
    item: ItemId,
    traits: &CharacterTraits,
) -> Result<TransferOutcome, String> {
    transfer_item_with_equipment(world, root, src, dest, item, traits, None)
}

/// Shared transfer implementation; the explicit equipment-aware entry
/// supplies character capacity semantics, unlike the legacy unequipped
/// slice. It validates unequip in PlayerEquipment before reaching here.
pub(super) fn transfer_item_with_equipment(
    world: &mut World<'_>,
    root: ContainerId,
    src: ContainerId,
    dest: ContainerId,
    item: ItemId,
    traits: &CharacterTraits,
    equipment: Option<&PlayerEquipment>,
) -> Result<TransferOutcome, String> {
    transfer_item_inner(world, root, src, dest, item, traits, equipment, false)
}

/// Session-only transfer helper that permits `"floor"` (`Ground`) as source or
/// destination in read-only sessions (never used when `--native-export` is active).
pub(super) fn transfer_item_with_equipment_and_floor(
    world: &mut World<'_>,
    root: ContainerId,
    src: ContainerId,
    dest: ContainerId,
    item: ItemId,
    traits: &CharacterTraits,
    equipment: Option<&PlayerEquipment>,
) -> Result<TransferOutcome, String> {
    transfer_item_inner(world, root, src, dest, item, traits, equipment, true)
}

#[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
fn transfer_item_inner(
    world: &mut World<'_>,
    root: ContainerId,
    src: ContainerId,
    dest: ContainerId,
    item: ItemId,
    traits: &CharacterTraits,
    equipment: Option<&PlayerEquipment>,
    allow_floor: bool,
) -> Result<TransferOutcome, String> {
    ordinary_container(world, root)?;
    if !allow_floor
        && (ordinary_container(world, src)?.type_name == "floor"
            || ordinary_container(world, dest)?.type_name == "floor")
    {
        return Err(unsupported("ground item transfer"));
    }
    let in_source = ordinary_container(world, src)?.items.contains(&item);
    let in_dest = ordinary_container(world, dest)?.items.contains(&item);
    let it = supported_item(world, item)?;
    // Lua isValid sets dontAdd=true for a vanished source; transferItem skips
    // already transferred first, then dontAdd, then favorite protection.
    if in_dest {
        if it.container != Some(dest) || (in_source && src != dest) {
            return Err("inconsistent destination ownership".into());
        }
        return Ok(TransferOutcome::AlreadyTransferred);
    }
    if !in_source {
        return Ok(TransferOutcome::MissingSource);
    }
    if src == dest || it.container != Some(src) {
        return Ok(TransferOutcome::Rejected);
    }
    let has_room = if let Some(equipment) = equipment {
        equipment.has_room_for_item(world, root, dest, item, traits)?
    } else {
        has_room_for_item(world, root, dest, item, traits)?
    };
    if !has_room {
        return Ok(TransferOutcome::Rejected);
    }
    if it.favorite && dest != root {
        return Ok(TransferOutcome::FavoriteProtected);
    }
    // AddItem checks the Java ID for duplicates. The Lua remove-first path
    // could otherwise strand the original object; this unsupported corrupt
    // identity case is rejected before mutation.
    if world.contains_id(dest, it.id) {
        return Err("duplicate destination item ID".into());
    }
    world.remove_item(src, item)?;
    let added = world.add_item(dest, item)?;
    if added != item {
        return Err("destination returned another item".into());
    }
    world.containers[src].has_been_looted = true;
    Ok(TransferOutcome::Moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::scripting::item::{Item, Value};
    use crate::zombie::scripting::script_manager::{ScriptManager, ScriptModule};

    fn manager() -> ScriptManager {
        let mut manager = ScriptManager::default();
        manager.module_list.push(ScriptModule {
            name: "Base".into(),
            ..Default::default()
        });
        let mut item = Item::new("Base", "TestNormal");
        item.set("displayName", Value::Str(Some("Test Normal".into())));
        item.unported.push(("weight".into(), "1.0".into()));
        manager.item_parse_order.push(item.full_name());
        manager.items.push(item);
        manager
    }

    /// IsoPlayer.getTorchStrength over getActiveLightItem: a torch script like 42.23's `Base.Torch`
    /// (`ActivatedItem = true`, `LightStrength = 2.0`, drainable) lights only when switched on with uses left; an
    /// ordinary item in the other hand does not count.
    #[test]
    fn torch_strength_needs_an_active_light_in_hand() {
        let mut manager = manager();
        let mut torch = Item::new("Base", "Torch");
        torch
            .unported
            .push(("itemtype".into(), "base:drainable".into()));
        torch.unported.push(("weight".into(), "1.0".into()));
        torch.set("activatedItem", Value::Bool(true));
        torch.set("lightStrength", Value::F32(2.0));
        torch.set("lightDistance", Value::I32(15));
        torch.set("torchCone", Value::Bool(true));
        manager.item_parse_order.push(torch.full_name());
        manager.items.push(torch);
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(5);
        let root = inv.root;
        let (t, n) = inv
            .with_equipment_world(
                &scripts,
                &SandboxOptions::default(),
                &GameTime::default(),
                1.0,
                |w, e| {
                    let t = w.create_item("Base.Torch")?.unwrap();
                    let n = w.create_item("Base.TestNormal")?.unwrap();
                    w.add_item(root, t)?;
                    w.add_item(root, n)?;
                    e.set_hands_unchecked(Some(n), Some(t));
                    Ok((t, n))
                },
            )
            .unwrap();
        assert_eq!(inv.torch_strength(), 0.0, "switched off");
        assert_eq!(inv.active_light_items(), []);
        inv.items[t].activated = true;
        assert_eq!(inv.active_light_item(), Some(t));
        assert_eq!(inv.torch_strength(), 2.0);
        let light = LightItem {
            distance: 15,
            strength: 2.0,
            cone: true,
            dot: 0.96,
        };
        assert_eq!(inv.active_light_items(), [light]);
        inv.items[t].uses = 0;
        assert_eq!(inv.torch_strength(), 0.0, "no uses left");
        assert!(!inv.items[n].is_emitting_light());
    }

    #[test]
    fn key_ring_identity_ownership_and_serialized_contents() {
        use crate::java_nio::{ByteBuffer, ByteBufferWriter};
        use crate::zombie::inventory::runtime::item::Kind;
        let mut manager = manager();
        for (name, ty) in [("Key1", "base:key"), ("KeyRing", "base:container")] {
            let mut item = Item::new("Base", name);
            item.unported.push(("itemtype".into(), ty.into()));
            item.unported.push(("weight".into(), "0.05".into()));
            if name == "KeyRing" {
                item.unported.push(("capacity".into(), "1".into()));
                item.set("weightReduction", Value::I32(85));
            }
            manager.item_parse_order.push(item.full_name());
            manager.items.push(item);
        }
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(123);
        let root = inv.root;
        let (ring, chest) = inv
            .with_world(
                &scripts,
                &SandboxOptions::default(),
                &GameTime::default(),
                1.0,
                |w| {
                    let chest = w.new_container("crate", 20);
                    let ring = w.create_item("Base.KeyRing")?.unwrap();
                    let key = w.create_item("Base.Key1")?.unwrap();
                    let Kind::KeyRing {
                        container: Some(inner),
                        ..
                    } = w.items[ring].kind
                    else {
                        panic!("missing ring");
                    };
                    assert_eq!(w.containers[inner].capacity, 1);
                    let Kind::Key { ref mut key_id, .. } = w.items[key].kind else {
                        panic!("missing key");
                    };
                    *key_id = 7341;
                    assert!(w.is_item_allowed(inner, key));
                    assert!(!w.is_item_allowed(inner, ring));
                    w.add_item(inner, key)?;
                    w.add_item(root, ring)?;
                    let mut bytes = ByteBufferWriter::new();
                    w.container_save(root, &mut bytes)?;
                    let mut restored = World::new(&scripts, SandboxOptions::default(), 1.0, 111);
                    let dest = restored.new_container("none", 50);
                    restored.container_load(dest, &mut ByteBuffer::wrap(bytes.bytes()), 249)?;
                    let ring2 = restored.containers[dest].items[0];
                    let Kind::KeyRing {
                        container: Some(inner2),
                        ..
                    } = restored.items[ring2].kind
                    else {
                        panic!("missing restored ring");
                    };
                    let key2 = restored.containers[inner2].items[0];
                    assert!(matches!(
                        restored.items[key2].kind,
                        Kind::Key { key_id: 7341, .. }
                    ));
                    Ok((ring, chest))
                },
            )
            .unwrap();
        assert_eq!(inv.key_ids(), vec![7341]);
        inv.with_world(
            &scripts,
            &SandboxOptions::default(),
            &GameTime::default(),
            1.0,
            |w| {
                assert_eq!(
                    transfer_item(w, root, root, chest, ring, &CharacterTraits::default())?,
                    TransferOutcome::Moved
                );
                Ok(())
            },
        )
        .unwrap();
        assert!(inv.key_ids().is_empty());
    }

    #[test]
    fn live_factory_and_transfer_preserve_ids_and_rng_across_borrows() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(123);
        let sandbox = SandboxOptions::default();
        let time = GameTime::default();
        let root = inv.root;
        let (item, chest, java_id, registry) = inv
            .with_world(&scripts, &sandbox, &time, 1.0, |w| {
                let chest = w.new_container("crate", 10);
                let item = add_normal_item_type(w, root, "Base.TestNormal")?.unwrap();
                Ok((item, chest, w.items[item].id, w.items[item].registry_id))
            })
            .unwrap();
        assert_eq!(registry, scripts.registry_id("Base.TestNormal"));
        assert_eq!(inv.items()[item].container, Some(root));
        assert_eq!(inv.current_carry_weight().unwrap(), 1.0);
        let draws = inv.random_draws();
        inv.with_world(&scripts, &sandbox, &time, 1.0, |w| {
            let traits = CharacterTraits::default();
            assert_eq!(effective_capacity(w, root, root, &traits)?, 50);
            assert_eq!(max_weight(w, root, root, 8)?, 8.0);
            assert_eq!(
                transfer_item(w, root, root, chest, item, &traits)?,
                TransferOutcome::Moved
            );
            assert_eq!(
                transfer_item(w, root, root, chest, item, &traits)?,
                TransferOutcome::AlreadyTransferred
            );
            assert_eq!(carry_weight(w, root)?, 0.0);
            assert_eq!(w.items[item].id, java_id);
            assert_eq!(w.items[item].registry_id, registry);
            assert_eq!(w.process_items, vec![item]);
            assert!(w.containers[root].has_been_looted);
            Ok(())
        })
        .unwrap();
        assert_eq!(inv.random_draws(), draws);
        assert_eq!(inv.items()[item].container, Some(chest));
        assert_eq!(inv.current_carry_weight().unwrap(), 0.0);
    }

    #[test]
    fn capacity_traits_favorite_and_duplicate_validation() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1.0, 123);
        let root = w.new_container("none", 50);
        let chest = w.new_container("crate", 1);
        let a = add_normal_item_type(&mut w, root, "Base.TestNormal")
            .unwrap()
            .unwrap();
        let b = add_normal_item_type(&mut w, chest, "Base.TestNormal")
            .unwrap()
            .unwrap();
        w.items[a].actual_weight = 0.2;
        w.items[b].actual_weight = 1.0;
        let mut traits = CharacterTraits::default();
        assert_eq!(
            transfer_item(&mut w, root, root, chest, a, &traits).unwrap(),
            TransferOutcome::Rejected
        );
        traits.add(ResourceLocation::of("Organized").unwrap());
        assert_eq!(effective_capacity(&w, root, chest, &traits).unwrap(), 2);
        assert_eq!(free_capacity(&w, root, chest, &traits).unwrap(), 1.0);
        assert!(has_room_for_weight(&w, root, chest, 1.0, &traits).unwrap());
        assert!(!has_room_for_weight(&w, root, chest, 1.01, &traits).unwrap());
        assert_eq!(effective_capacity(&w, root, root, &traits).unwrap(), 50);
        let floor = w.new_container("floor", 50);
        assert_eq!(effective_capacity(&w, root, floor, &traits).unwrap(), 50);
        assert!(has_room_for_item(&w, root, floor, a, &traits).unwrap());
        assert!(transfer_item(&mut w, root, root, floor, a, &traits).is_err());
        w.items[a].favorite = true;
        assert_eq!(
            transfer_item(&mut w, root, root, chest, a, &traits).unwrap(),
            TransferOutcome::FavoriteProtected
        );
        w.items[a].favorite = false;
        w.items[b].id = w.items[a].id;
        assert!(transfer_item(&mut w, root, root, chest, a, &traits).is_err());
        assert_eq!(w.items[a].container, Some(root));
        assert_eq!(w.containers[root].items, vec![a]);
        assert_eq!(w.containers[chest].items, vec![b]);
    }

    #[test]
    fn external_factory_rng_and_arena_survive_returned_error() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(99);
        let mut rand = RandAbstract::new(Random::new(123));
        let root = inv.root;
        let result: Result<(), String> = inv.with_world_rng(
            &scripts,
            &SandboxOptions::default(),
            &GameTime::default(),
            1.0,
            &mut rand,
            |w| {
                add_normal_item_type(w, root, "Base.TestNormal")?.unwrap();
                Err("test error after factory".into())
            },
        );
        assert!(result.is_err());
        assert_eq!(rand.id(), 2);
        assert_eq!(inv.random_draws(), 0);
        assert_eq!(inv.containers()[root].items.len(), 1);
        assert_eq!(inv.current_carry_weight().unwrap(), 1.0);
    }
}
