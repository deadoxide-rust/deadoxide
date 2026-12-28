//! zombie.inventory.InventoryItem and the item classes `Item.InstanceItem` makes of the scripts the port models:
//! ComboItem (`ItemType.NORMAL`), DrainableComboItem, Food, Literature and InventoryContainer (a bag).
use super::alarm_clock::AlarmClockData;
use super::clothing::{parse_blood_location, ClothingData as GeneralClothingData};
use super::hand_weapon::{HandWeaponData, WeaponPartData};
use super::map_item::MapItemData;
use super::moveable::MoveableData;
use super::visual::Visual;
use crate::java::Random;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem;
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_complex, script_float, script_int, script_str, script_weight_capacity,
    unported,
};
use crate::zombie::scripting::item::Item;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// An item of `World::items`.
pub type ItemId = usize;
/// A container of `World::containers`.
pub type ContainerId = usize;

pub fn is_key_ring_script(item: &Item) -> bool {
    item.name == "KeyRing"
        || ResourceLocation::of("base:keyring").is_ok_and(|tag| item.tags.contains(&tag))
}

/// Scoped original bags admitted by the fork's native player-save path.
/// This is deliberately narrower than `ItemType::Container`: the general
/// InventoryContainer factory must not use this save-specific allowlist.
pub fn is_material_bag(full_type: &str) -> bool {
    matches!(full_type, "Base.Plasticbag" | "Base.Garbagebag")
}

/// `StringUtils.moduleDotType(module, type)`: a type that holds a '.' is already a full type.
pub fn module_dot_type(module: &str, type_name: Option<&str>) -> Option<String> {
    type_name.map(|t| {
        if t.contains('.') {
            t.to_string()
        } else {
            format!("{module}.{t}")
        }
    })
}

/// zombie.inventory.types.Food: the fields that class adds to `InventoryItem`.
#[derive(Clone, Debug)]
pub struct FoodData {
    pub bad_cold: bool,
    pub good_hot: bool,
    pub heat: f32,
    pub end_change: f32,
    pub hung_change: f32,
    pub rotten: bool,
    pub dangerous_uncooked: bool,
    pub last_cook_minute: i32,
    pub thirst_change: f32,
    pub poison: bool,
    pub replace_on_cooked: Option<Vec<String>>,
    pub base_hunger: f32,
    pub is_spice: bool,
    pub is_tainted: bool,
    pub poison_detection_level: i32,
    pub poison_level_for_recipe: i32,
    pub use_for_poison: i32,
    pub poison_power: i32,
    pub food_type: Option<String>,
    pub remove_negative_effect_on_cooked: bool,
    pub on_cooked: Option<String>,
    pub flu_reduction: i32,
    pub food_sickness_change: i32,
    pub pain_reduction: f32,
    pub herbalist_type: Option<String>,
    pub carbohydrates: f32,
    pub lipids: f32,
    pub proteins: f32,
    pub calories: f32,
    pub packaged: bool,
    pub freezing_time: f32,
    pub frozen: bool,
    pub can_be_frozen: bool,
    pub last_frozen_update: f32,
    pub replace_on_rotten: Option<String>,
    pub rotten_time: f32,
    pub compost_time: f32,
    pub on_eat: Option<String>,
    pub bad_in_microwave: bool,
    pub cooked_in_microwave: bool,
    pub temperature_time_accum: f32,
    pub chef: Option<String>,
    pub spices: Option<Vec<String>>,
    pub milk_qty: i32,
    pub milk_type: Option<String>,
}

/// zombie.inventory.types.DrainableComboItem: the fields that class adds to `InventoryItem`.
#[derive(Clone, Debug)]
pub struct DrainableData {
    pub use_while_equiped: bool,
    pub use_while_unequiped: bool,
    pub ticks_per_equip_use: i32,
    pub use_delta: f32,
    pub ticks: f32,
    pub replace_on_deplete: Option<String>,
    pub replace_on_deplete_full_type: Option<String>,
    pub replace_on_cooked: Option<Vec<String>>,
    pub on_cooked: Option<String>,
    pub can_consolidate: bool,
    pub weight_empty: f32,
    pub on_eat: Option<String>,
    pub last_update_minutes: i32,
    pub heat: f32,
    pub last_cook_minute: i32,
    pub towel_wetness_accumulator: f32,
}

/// zombie.inventory.types.Literature: the fields that class adds to `InventoryItem`.
#[derive(Clone, Debug)]
pub struct LiteratureData {
    pub already_read: bool,
    pub number_of_pages: i32,
    pub book_name: String,
    pub lvl_skill_trained: i32,
    pub num_levels_trained: i32,
    pub skill_trained: String,
    pub already_read_pages: i32,
    pub can_be_write: bool,
    pub page_to_write: i32,
    /// `customPages` (a HashMap of page number 1.. to text): the texts in page order
    pub custom_pages: Option<Vec<String>>,
    pub locked_by: Option<String>,
    pub learned_recipes: Option<Vec<String>>,
}

/// Only these actual scripts have a bounded non-combat live representation.
pub fn is_window_tool(name: &str) -> bool {
    matches!(
        name,
        "Base.Hammer"
            | "Base.Crowbar"
            | "Base.Plank"
            | "Base.MetalBar"
            | "Base.HuntingKnife"
            | "Base.Machete"
            | "Base.MeatCleaver"
    )
}

/// HandWeapon classes whose stock native subclass fields are implemented.
pub fn is_native_stock_weapon(name: &str) -> bool {
    is_window_tool(name) || is_detachable_semiauto(name)
}

/// Stock v249 detachable-magazine weapons with automatic chamber feed and
/// no selectable automatic fire mode. Mechanical parameters come from scripts.
pub const DETACHABLE_SEMIAUTO_TYPES: [&str; 6] = [
    "Base.Pistol",
    "Base.Pistol2",
    "Base.Pistol3",
    "Base.AssaultRifle2",
    "Base.JS14_Rifle",
    "Base.TrapperCarbine",
];
pub fn is_detachable_semiauto(name: &str) -> bool {
    DETACHABLE_SEMIAUTO_TYPES.contains(&name)
}
pub fn is_detachable_magazine(name: &str) -> bool {
    matches!(
        name,
        "Base.9mmClip" | "Base.45Clip" | "Base.44Clip" | "Base.M14Clip" | "Base.JS14_Clip"
    )
}

/// The three original integer attributes of a fresh hammer's tool head.
/// AttributeContainer copies these values from the script; no RNG is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolHead {
    pub condition: i32,
    pub max: i32,
    pub times_repaired: i32,
}

/// The bounded clean Clothing runtime class. Unlike ClothingSave this is
/// created from the script and actual installed asset, with live condition,
/// wetness and visual state. Dirty/bloody clothing and patch mechanics are
/// outside the admitted accessory slice.
#[derive(Clone, Debug)]
pub struct ClothingData {
    pub body_location: ResourceLocation,
    pub sprite_name: Option<String>,
    pub temperature: f32,
    pub insulation: f32,
    pub wind_resistance: f32,
    pub water_resistance: f32,
    pub blood_level: f32,
    pub dirtiness: f32,
    pub wetness: f32,
    pub weight_wet: f32,
    pub last_wetness_update: f32,
    pub condition_lower_chance: i32,
    pub stomp_power: f32,
    pub run_speed_modifier: f32,
    pub combat_speed_modifier: f32,
    pub remove_on_broken: bool,
    pub can_have_holes: bool,
    pub bite_defense: f32,
    pub scratch_defense: f32,
    pub bullet_defense: f32,
    pub neck_protection_modifier: f32,
    pub chance_to_fall: i32,
    pub asset: ClothingItem,
    pub visual: ItemVisual,
}

/// The original static clean glasses, without visual tints, decals, palettes,
/// blood clothing coverage or special item components.
pub fn is_clean_clothing(name: &str) -> bool {
    matches!(
        name,
        "Base.Glasses_Aviators"
            | "Base.Glasses"
            | "Base.Glasses_Sun"
            | "Base.NoseStud_Gold"
            | "Base.NoseStud_Silver"
    )
}

impl ClothingData {
    pub(super) fn from_script(script: &Item) -> Result<Self, String> {
        let defense = |key| -> Result<f32, String> {
            let value = match script_complex(script, key) {
                None => 0.0,
                Some(v) => crate::java::parse_float(crate::java::trim(v))
                    .ok_or_else(|| format!("invalid clothing defense {key}"))?,
            };
            Ok(value.min(100.0))
        };
        let location =
            script_complex(script, "bodylocation").ok_or("missing clothing body location")?;
        Ok(Self {
            body_location: ResourceLocation::of(crate::java::trim(location))?,
            sprite_name: text(script, "spriteName"),
            temperature: script_float(script, "temperature"),
            insulation: script_float(script, "insulation"),
            wind_resistance: script_float(script, "windresist"),
            water_resistance: script_float(script, "waterresist"),
            blood_level: 0.0,
            dirtiness: 0.0,
            wetness: 0.0,
            weight_wet: script_float(script, "weightWet"),
            last_wetness_update: 0.0,
            condition_lower_chance: script_int(script, "conditionLowerChance"),
            stomp_power: script_float(script, "stompPower"),
            run_speed_modifier: script_float(script, "runSpeedModifier"),
            combat_speed_modifier: script_float(script, "combatSpeedModifier"),
            remove_on_broken: script_bool(script, "removeOnBroken"),
            can_have_holes: script_bool(script, "canHaveHoles"),
            bite_defense: defense("bitedefense")?,
            scratch_defense: defense("scratchdefense")?,
            bullet_defense: defense("bulletdefense")?,
            neck_protection_modifier: script_float(script, "neckProtectionModifier"),
            chance_to_fall: script_int(script, "chanceToFall"),
            asset: ClothingItem::default(),
            visual: ItemVisual::default(),
        })
    }
}

/// The class of an item (what `Item.InstanceItem` made of the script) with the fields only that class has.
#[derive(Clone, Debug)]
pub enum Kind {
    /// zombie.inventory.types.ComboItem
    Combo,
    /// Key's subclass fields (the base InventoryItem key_id is separate).
    Key {
        key_id: i32,
        number_of_key: i8,
        padlock: bool,
        digital_padlock: bool,
    },
    /// Original InventoryContainer restricted to scripts marked keyring.
    KeyRing {
        container: Option<ContainerId>,
        weight_reduction: i32,
        can_be_equipped: Option<String>,
    },
    /// Ordinary InventoryContainer; `canBeEquipped` is the script's original ItemBodyLocation.
    Bag {
        container: Option<ContainerId>,
        weight_reduction: i32,
        can_be_equipped: Option<String>,
    },
    /// Unequipped ordinary HandWeapon used as a window construction tool/material.
    WindowTool,
    /// Base.BrokenGlass Moveable, retaining its actual original world sprite variant.
    BrokenGlass(u8),
    Drainable(DrainableData),
    Food(Box<FoodData>),
    Literature(LiteratureData),
    Clothing(Box<ClothingData>),
    GeneralClothing(Box<GeneralClothingData>),
    HandWeapon(Box<HandWeaponData>),
    WeaponPart(WeaponPartData),
    AlarmClock(AlarmClockData),
    AlarmClockClothing(Box<GeneralClothingData>, AlarmClockData),
    Map(Box<MapItemData>),
    /// zombie.inventory.types.KeyRing (`ItemType.KEY_RING`).
    RuntimeKeyRing,
    /// zombie.inventory.types.Moveable (`ItemType.MOVEABLE`).
    Moveable(Box<MoveableData>),
    /// zombie.inventory.types.Radio (`ItemType.RADIO`, extends `Moveable` with `DeviceData`).
    Radio(
        Box<MoveableData>,
        Box<crate::zombie::radio::devices::device_data::DeviceData>,
    ),
}

/// zombie.inventory.types.HandWeapon: external magazine and chamber state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirearmData {
    pub magazine_type: String,
    pub have_chamber: bool,
    pub contains_clip: bool,
    pub round_chambered: bool,
    pub spent_round_chambered: bool,
    pub jammed: bool,
}

/// zombie.inventory.InventoryItem (and its subclass fields in `kind`).
#[derive(Clone, Debug)]
pub struct LiveItem {
    /// The components of an item of `World::session`, as GameEntity.saveEntity writes them: (component id, bytes)
    pub components: Vec<(i16, Vec<u8>)>,
    /// The item script (`scriptItem`): an index into the scripts' items.
    pub script: usize,
    pub item_type: ItemType,
    pub kind: Kind,
    /// Scoped live FluidContainer; None for items without this component.
    pub fluid: Option<super::fluid::FluidContainer>,
    pub container: Option<ContainerId>,
    pub name: String,
    pub original_name: String,
    pub module: String,
    pub type_name: String,
    pub full_type: String,
    pub id: i32,
    pub condition: i32,
    pub condition_max: i32,
    /// Original Attributes component for the admitted hammer.
    pub tool_head: Option<ToolHead>,
    pub sharpness: Option<f32>,
    /// Native Attributes component insertion order (IDs 0, 1, 2, 4).
    pub weapon_attribute_order: Vec<u8>,
    pub weapon_script_info: bool,
    /// HandWeapon's live chamber and detachable magazine fields.
    pub firearm: Option<FirearmData>,
    /// The copy of an item the session's player holds (`PlayerInventory::mirror_hands`)
    pub mirror: Option<Box<crate::zombie::characters::held_items::HeldItem>>,
    /// Key Attributes component, ordered by native attribute insertion order.
    pub key_origin: Option<Vec<(u8, i32)>>,
    /// EntityScriptInfo (original item script), appended by GameEntityFactory.
    pub key_script_info: Option<String>,
    pub uses: i32,
    pub count: i32,
    pub age: f32,
    pub last_aged: f32,
    pub is_cookable: bool,
    pub cooking_time: f32,
    pub minutes_to_cook: f32,
    pub minutes_to_burn: f32,
    pub cooked: bool,
    pub burnt: bool,
    pub off_age: i32,
    pub off_age_max: i32,
    pub weight: f32,
    pub actual_weight: f32,
    pub custom_weight: bool,
    pub replace_on_use: Option<String>,
    pub replace_on_use_full_type: Option<String>,
    pub boredom_change: f32,
    pub unhappy_change: f32,
    pub stress_change: f32,
    pub fatigue_change: f32,
    pub food_sickness_change: i32,
    pub extra_items: Vec<String>,
    pub can_stack: bool,
    pub activated: bool,
    pub can_be_activated: bool,
    /// `lightStrength` (`Item.InstanceItem`: `setLightStrength(script.lightStrength)`)
    pub light_strength: f32,
    pub light_distance: i32,
    pub torch_cone: bool,
    /// `scriptItem.torchDot`
    pub torch_dot: f32,
    pub item_heat: f32,
    pub is_wet: bool,
    pub wet_cooldown: f32,
    /// `itemWhenDry`
    pub item_when_dry: Option<String>,
    pub registry_id: i16,
    pub key_id: i32,
    pub favorite: bool,
    /// `broken` (`setBroken(condition <= 0)`)
    pub broken: bool,
    /// `modelIndex` (-1 until `synchWithVisual` picks one)
    pub model_index: i32,
    /// `ammoType.getItemKey()` of the script's `AmmoType` (the item type of the rounds it holds)
    pub ammo_item: Option<String>,
    pub max_ammo: i32,
    pub current_ammo_count: i32,
    pub is_initialised: bool,
    pub have_been_repaired: i32,
    pub time_multiplier: f32,
    pub last_update_ms: i64,
    /// `itemCapacity`
    pub item_capacity: f32,
    pub custom_color: bool,
    /// `col` (r, g, b, a)
    pub col: [f32; 4],
    pub color_red: f32,
    pub color_green: f32,
    pub color_blue: f32,
    /// `table` (modData): `None` until `getModData()` makes it
    pub mod_data: Option<KahluaTable>,
    pub byte_data: Option<Vec<u8>>,
    pub custom_name: bool,
    pub remote_control_id: i32,
    pub remote_range: i32,
    pub worker: Option<String>,
    pub stash_map: Option<String>,
    pub zombie_infected: bool,
    pub attached_slot: i32,
    pub attached_slot_type: Option<String>,
    pub attached_to_model: Option<String>,
    pub max_capacity: i32,
    pub recorded_media_index: i16,
    pub world_x_rotation: f32,
    pub world_y_rotation: f32,
    pub world_z_rotation: f32,
    pub world_scale: f32,
    /// `visual` (an ItemVisual): made by `getVisual` for a bag or clothing item whose clothing asset is ready, or loaded
    pub visual: Option<Visual>,
}

fn text(item: &Item, name: &str) -> Option<String> {
    script_str(item, name).map(str::to_string)
}

/// zombie.scripting.objects.Item.InstanceItem: shared `Clothing` construction for `ItemType.CLOTHING` and
/// `ItemType.ALARM_CLOCK_CLOTHING` (`paletteChoices` draw, `new Clothing(...)` color draw, clothing setters).
fn build_clothing_data(
    item: &Item,
    rand: &mut RandAbstract<Random>,
    world_age_hours: f32,
) -> ([f32; 4], Box<GeneralClothingData>) {
    let palette = script_complex(item, "palettes").and_then(|v| {
        let choices: Vec<&str> = crate::java::split_char(v, '/')
            .into_iter()
            .map(crate::java::trim)
            .collect();
        if choices.is_empty() {
            None
        } else {
            let idx = rand.next(choices.len() as i32) as usize;
            Some(choices[idx].to_string())
        }
    });
    let r = rand.next(255) as f32 / 255.0f32;
    let g = rand.next(255) as f32 / 255.0f32;
    let b = rand.next(255) as f32 / 255.0f32;
    let def = |k: &str| {
        script_complex(item, k)
            .and_then(|v| crate::java::parse_float(crate::java::trim(v)))
            .map_or(0.0f32, |x| x.min(100.0f32))
    };
    let data = Box::new(GeneralClothingData {
        temperature: script_float(item, "temperature"),
        insulation: script_float(item, "insulation"),
        windresistance: script_float(item, "windresist"),
        water_resistance: script_float(item, "waterresist"),
        patches: None,
        sprite_name: text(item, "spriteName"),
        palette,
        blood_level: 0.0,
        dirtyness: 0.0,
        wetness: 0.0,
        weight_wet: script_float(item, "weightWet"),
        last_wetness_update: world_age_hours,
        condition_lower_chance: script_int(item, "conditionLowerChance"),
        stomp_power: script_float(item, "stompPower"),
        run_speed_modifier: script_float(item, "runSpeedModifier"),
        combat_speed_modifier: script_float(item, "combatSpeedModifier"),
        remove_on_broken: script_bool(item, "removeOnBroken"),
        can_have_holes: script_bool(item, "canHaveHoles"),
        bite_defense: def("bitedefense"),
        scratch_defense: def("scratchdefense"),
        bullet_defense: def("bulletdefense"),
        neck_protection_modifier: script_float(item, "neckProtectionModifier"),
        chance_to_fall: script_int(item, "chanceToFall"),
        blood_clothing_type: script_complex(item, "bloodlocation").map(parse_blood_location),
    });
    ([r, g, b, 1.0], data)
}

impl LiveItem {
    /// zombie.scripting.objects.Item.InstanceItem for `item_type`s Normal, Drainable, Food, Literature and Container: the
    /// class constructor, the class branch's setters and the setters after it, in the original's order. A bag's own
    /// `ItemContainer` is made by the caller (`World::create_item`: it lives in the arena of the world). Every other
    /// class (and a script with a component, `OnCreate` or an ammo type) is `Err("not ported: ...")`.
    /// Script defaults for callers that do not admit live items.
    pub fn instance(script: usize, item: &Item, item_type: ItemType) -> Result<LiveItem, String> {
        Self::instance_with_rng(
            script,
            item,
            item_type,
            None,
            &mut RandAbstract::new(Random::new(0)),
            0.0,
        )
    }

    pub fn instance_with_rng(
        script: usize,
        item: &Item,
        item_type: ItemType,
        scripts: Option<&super::world::Scripts<'_>>,
        rand: &mut RandAbstract<Random>,
        world_age_hours: f32,
    ) -> Result<LiveItem, String> {
        let ammo_item = match script_complex(item, "ammotype") {
            None => None,
            Some(v) => Some(
                ammo_item_key(crate::java::trim(v))
                    .ok_or_else(|| unported(format!("AmmoType {v} ({})", item.full_name())))?
                    .to_string(),
            ),
        };
        if !matches!(
            item_type,
            ItemType::Normal
                | ItemType::Drainable
                | ItemType::Food
                | ItemType::Literature
                | ItemType::Container
                | ItemType::Clothing
                | ItemType::Weapon
                | ItemType::WeaponPart
                | ItemType::Key
                | ItemType::AlarmClock
                | ItemType::AlarmClockClothing
                | ItemType::Map
                | ItemType::KeyRing
                | ItemType::Moveable
                | ItemType::Radio
        ) || (item_type == ItemType::Radio && scripts.is_none_or(|s| s.radio_channels.is_none()))
        {
            return Err(unported(format!("item class {item_type:?}")));
        }
        let display = match item.get("displayName") {
            Some(crate::zombie::scripting::item::Value::Str(Some(s))) => s.clone(),
            _ => String::new(),
        };
        let module = item.module.clone();
        let mut it = LiveItem {
            components: Vec::new(),
            script,
            item_type,
            kind: match item_type {
                ItemType::Key => Kind::Key {
                    key_id: -1,
                    number_of_key: if script_bool(item, "padlock") { 2 } else { 0 },
                    padlock: script_bool(item, "padlock"),
                    digital_padlock: script_bool(item, "digitalPadlock"),
                },
                ItemType::Container if is_key_ring_script(item) => Kind::KeyRing {
                    container: None,
                    weight_reduction: script_int(item, "weightReduction").clamp(0, 100),
                    can_be_equipped: script_complex(item, "canbeequipped")
                        .map(|v| crate::java::trim(v).to_string()),
                },
                ItemType::Container => Kind::Bag {
                    container: None,
                    weight_reduction: script_int(item, "weightReduction").clamp(0, 100),
                    can_be_equipped: script_complex(item, "canbeequipped")
                        .map(|v| crate::java::trim(v).to_string()),
                },
                ItemType::Weapon => Kind::WindowTool,
                ItemType::Moveable
                    if item.full_name() == "Base.BrokenGlass"
                        && script_str(item, "worldObjectSprite") == Some("brokenglass_1_0") =>
                {
                    Kind::BrokenGlass(0)
                }
                ItemType::KeyRing => Kind::RuntimeKeyRing,
                _ => Kind::Combo,
            },
            fluid: None,
            container: None,
            name: display.clone(),
            original_name: display,
            module: module.clone(),
            type_name: item.name.clone(),
            full_type: format!("{module}.{}", item.name),
            id: 0,
            condition: 10,
            condition_max: 10,
            tool_head: None,
            sharpness: None,
            weapon_attribute_order: Vec::new(),
            weapon_script_info: false,
            firearm: None,
            mirror: None,
            key_origin: None,
            key_script_info: None,
            uses: 1,
            count: 1,
            age: 0.0,
            last_aged: -1.0,
            is_cookable: false,
            cooking_time: 0.0,
            minutes_to_cook: 60.0,
            minutes_to_burn: 120.0,
            cooked: false,
            burnt: false,
            off_age: 1_000_000_000,
            off_age_max: 1_000_000_000,
            weight: 1.0,
            actual_weight: 1.0,
            custom_weight: false,
            replace_on_use: None,
            replace_on_use_full_type: None,
            boredom_change: 0.0,
            unhappy_change: 0.0,
            stress_change: 0.0,
            fatigue_change: 0.0,
            food_sickness_change: 0,
            extra_items: Vec::new(),
            can_stack: false,
            activated: false,
            can_be_activated: false,
            light_strength: 0.0,
            light_distance: 0,
            torch_cone: false,
            torch_dot: 0.96,
            item_heat: 1.0,
            is_wet: false,
            wet_cooldown: -1.0,
            item_when_dry: None,
            registry_id: -1,
            key_id: -1,
            favorite: false,
            broken: false,
            model_index: -1,
            ammo_item: None,
            max_ammo: 0,
            current_ammo_count: 0,
            is_initialised: false,
            have_been_repaired: 0,
            time_multiplier: 0.0,
            last_update_ms: -1,
            item_capacity: -1.0,
            custom_color: false,
            col: [1.0; 4],
            color_red: 1.0,
            color_green: 1.0,
            color_blue: 1.0,
            mod_data: None,
            byte_data: None,
            custom_name: false,
            remote_control_id: -1,
            remote_range: 0,
            worker: None,
            stash_map: None,
            zombie_infected: false,
            attached_slot: -1,
            attached_slot_type: None,
            attached_to_model: None,
            max_capacity: -1,
            recorded_media_index: -1,
            world_x_rotation: 0.0,
            world_y_rotation: 0.0,
            world_z_rotation: -1.0,
            world_scale: 1.0,
            visual: None,
        };
        let mut moveable_weight_override: Option<f32> = None;
        match item_type {
            ItemType::Food => {
                // the Food constructor, then the class branch of Item.InstanceItem
                let hunger = script_float(item, "hungerChange");
                let replace_on_cooked = script_complex(item, "replaceoncooked").map(|v| {
                    crate::java::split_char(crate::java::trim(v), ';')
                        .into_iter()
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                });
                it.kind = Kind::Food(Box::new(FoodData {
                    bad_cold: script_bool(item, "badCold"),
                    good_hot: script_bool(item, "goodHot"),
                    heat: 1.0,
                    end_change: script_float(item, "enduranceChange") / 100.0f32,
                    hung_change: hunger / 100.0f32,
                    rotten: false,
                    dangerous_uncooked: script_bool(item, "dangerousUncooked"),
                    last_cook_minute: 0,
                    thirst_change: script_float(item, "thirstChange") / 100.0f32,
                    poison: script_bool(item, "poison"),
                    replace_on_cooked,
                    base_hunger: hunger / 100.0f32,
                    is_spice: script_bool(item, "spice"),
                    is_tainted: false,
                    poison_detection_level: -1,
                    poison_level_for_recipe: script_int(item, "poisonDetectionLevel"),
                    use_for_poison: script_int(item, "useForPoison"),
                    poison_power: script_int(item, "poisonPower"),
                    food_type: text(item, "foodType"),
                    remove_negative_effect_on_cooked: script_bool(
                        item,
                        "removeNegativeEffectOnCooked",
                    ),
                    on_cooked: text(item, "onCooked"),
                    flu_reduction: script_int(item, "fluReduction"),
                    food_sickness_change: script_int(item, "foodSicknessChange"),
                    pain_reduction: script_int(item, "painReduction") as f32,
                    herbalist_type: text(item, "herbalistType"),
                    carbohydrates: script_float(item, "carbohydrates"),
                    lipids: script_float(item, "lipids"),
                    proteins: script_float(item, "proteins"),
                    calories: script_float(item, "calories"),
                    packaged: script_bool(item, "packaged"),
                    freezing_time: 0.0,
                    frozen: false,
                    can_be_frozen: !script_bool(item, "cantBeFrozen"),
                    last_frozen_update: -1.0,
                    replace_on_rotten: text(item, "replaceOnRotten"),
                    rotten_time: 0.0,
                    compost_time: 0.0,
                    on_eat: text(item, "onEat"),
                    bad_in_microwave: script_bool(item, "badInMicrowave"),
                    cooked_in_microwave: false,
                    temperature_time_accum: 0.0,
                    chef: None,
                    spices: None,
                    milk_qty: 0,
                    milk_type: None,
                }));
                it.off_age = script_int(item, "daysFresh");
                it.off_age_max = script_int(item, "daysTotallyRotten");
                it.is_cookable = script_bool(item, "isCookable");
                it.minutes_to_cook = script_int(item, "minutesToCook") as f32;
                it.minutes_to_burn = script_int(item, "minutesToBurn") as f32;
                it.set_replace_on_use(text(item, "replaceOnUse"));
                it.food_sickness_change = script_int(item, "foodSicknessChange");
            }
            ItemType::Literature => {
                it.kind = Kind::Literature(LiteratureData {
                    already_read: false,
                    number_of_pages: script_int(item, "numberOfPages"),
                    book_name: it.name.clone(),
                    lvl_skill_trained: script_int(item, "lvlSkillTrained"),
                    num_levels_trained: script_int(item, "numLevelsTrained"),
                    skill_trained: text(item, "skillTrained").unwrap_or_else(|| "None".into()),
                    already_read_pages: 0,
                    can_be_write: script_bool(item, "canBeWrite"),
                    page_to_write: script_int(item, "pageToWrite"),
                    custom_pages: None,
                    locked_by: None,
                    learned_recipes: None,
                });
                it.set_replace_on_use(text(item, "replaceOnUse"));
            }
            ItemType::Clothing => {
                // `Item.InstanceItem` for `ItemType.CLOTHING`: `paletteChoices` draw (if any), then `new Clothing(...)`
                // which draws `new Color(Rand.Next(255), Rand.Next(255), Rand.Next(255))` and sets `lastWetnessUpdate`
                let (col, data) = build_clothing_data(item, rand, world_age_hours);
                it.col = col;
                it.kind = if is_clean_clothing(&it.full_type) {
                    let mut clean = ClothingData::from_script(item)?;
                    clean.last_wetness_update = world_age_hours;
                    Kind::Clothing(Box::new(clean))
                } else {
                    Kind::GeneralClothing(data)
                };
            }
            ItemType::Container => {
                // `new InventoryContainer(...)`, then `setItemCapacity(capacity)`, `setCapacity(capacity)`,
                // `setWeightReduction(weightReduction)` and `setCanBeEquipped(canBeEquipped)`; the ItemContainer
                // (type = the script's name, `containingItem` this item) is `World::create_item`'s
                let (_, capacity) = script_weight_capacity(item);
                it.item_capacity = capacity as f32;
                it.kind = if is_key_ring_script(item) {
                    Kind::KeyRing {
                        container: None,
                        weight_reduction: script_int(item, "weightReduction").clamp(0, 100),
                        can_be_equipped: script_complex(item, "canbeequipped")
                            .map(|v| crate::java::trim(v).to_string()),
                    }
                } else {
                    Kind::Bag {
                        container: None,
                        weight_reduction: script_int(item, "weightReduction").clamp(0, 100),
                        can_be_equipped: script_complex(item, "canbeequipped")
                            .map(|v| crate::java::trim(v).to_string()),
                    }
                };
            }
            ItemType::Drainable => {
                let replace = text(item, "replaceOnDeplete");
                let full = module_dot_type(&module, replace.as_deref());
                it.kind = Kind::Drainable(DrainableData {
                    use_while_equiped: script_bool(item, "useWhileEquipped"),
                    use_while_unequiped: script_bool(item, "useWhileUnequipped"),
                    ticks_per_equip_use: script_int(item, "ticksPerEquipUse"),
                    use_delta: script_float(item, "useDelta"),
                    ticks: 0.0,
                    replace_on_deplete: replace,
                    replace_on_deplete_full_type: full,
                    replace_on_cooked: script_complex(item, "replaceoncooked").map(|v| {
                        crate::java::split_char(crate::java::trim(v), ';')
                            .into_iter()
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    }),
                    on_cooked: text(item, "onCooked"),
                    can_consolidate: !script_bool(item, "cantBeConsolided"),
                    weight_empty: script_float(item, "weightEmpty"),
                    on_eat: text(item, "onEat"),
                    last_update_minutes: -1,
                    heat: 1.0,
                    last_cook_minute: 0,
                    towel_wetness_accumulator: 0.0,
                });
                it.is_cookable = script_bool(item, "isCookable");
                it.minutes_to_cook = script_int(item, "minutesToCook") as f32;
            }
            ItemType::Weapon if is_native_stock_weapon(&it.full_type) => {
                it.kind = Kind::WindowTool;
            }
            ItemType::Weapon => {
                // `Item.InstanceItem` for `ItemType.WEAPON`: `new HandWeapon(...)` then the weapon setters
                it.kind = Kind::HandWeapon(Box::new(Self::script_hand_weapon(item)));
            }
            ItemType::WeaponPart => {
                it.kind = Kind::WeaponPart(WeaponPartData {
                    part_type: text(item, "partType"),
                    weight_modifier: script_float(item, "weightModifier"),
                    use_delta: script_float(item, "useDelta"),
                });
            }
            ItemType::Key => {
                let padlock = script_bool(item, "padlock");
                let digital_padlock = script_bool(item, "digitalPadlock");
                let key_id = if padlock { rand.next(10_000_000) } else { -1 };
                it.kind = Kind::Key {
                    key_id,
                    padlock,
                    number_of_key: if padlock { 2 } else { 0 },
                    digital_padlock,
                };
            }
            ItemType::AlarmClock => {
                let ac = AlarmClockData::new_clock(
                    &it.name,
                    text(item, "alarmSound"),
                    script_int(item, "soundRadius"),
                    rand,
                );
                it.kind = Kind::AlarmClock(ac);
            }
            ItemType::AlarmClockClothing => {
                let (col, clothing) = build_clothing_data(item, rand, world_age_hours);
                it.col = col;
                let ac = AlarmClockData::new_clothing(
                    &it.full_type,
                    text(item, "alarmSound"),
                    script_int(item, "soundRadius"),
                    rand,
                );
                it.kind = Kind::AlarmClockClothing(clothing, ac);
            }
            ItemType::Map => {
                // `Item.InstanceItem` for `ItemType.MAP`: `map` script field, or `MapDefinitions.pickRandom()` -> `"Default"` when empty
                let map_id = text(item, "map")
                    .filter(|s| !crate::zombie::util::string_utils::is_null_or_whitespace(Some(s)))
                    .or_else(|| Some("Default".to_string()));
                it.kind = Kind::Map(Box::new(MapItemData {
                    map_id,
                    symbols: Default::default(),
                }));
            }
            ItemType::KeyRing => {
                it.kind = Kind::RuntimeKeyRing;
            }
            ItemType::Radio => {
                let channels = scripts.and_then(|s| s.radio_channels);
                let channels = channels.ok_or("not ported: a radio without the channel lists")?;
                let device = super::radio::device_data(item, channels, rand);
                // Radio.ReadFromWorldSprite: the sprite's CustomItem is not looked up (NOT PORTED; no radio's sprite is
                // checked for IsMoveAble here)
                let moveable = MoveableData {
                    world_sprite: text(item, "worldObjectSprite").unwrap_or_default(),
                    ..MoveableData::default()
                };
                it.kind = Kind::Radio(Box::new(moveable), Box::new(device));
            }
            ItemType::Moveable => {
                let mut mv = MoveableData::default();
                if let Some(ws) = text(item, "worldObjectSprite") {
                    if let Some((sprites, alias)) = scripts.and_then(|s| s.sprites.as_ref()) {
                        if let Some(&sref) = sprites.named_map.get(&ws) {
                            let spr = sprites.sprite(sref);
                            let props = &spr.properties;
                            if props.has_str(alias, "IsMoveAble") {
                                mv.world_sprite = ws;
                                let pw = props
                                    .get(alias, "PickUpWeight")
                                    .and_then(crate::java::parse_float)
                                    .map_or(1.0f32, |v| v / 10.0f32);
                                moveable_weight_override = Some(pw);
                                it.custom_weight = true;
                                if let Some(ci) = props.get(alias, "CustomItem") {
                                    mv.custom_item = Some(ci.to_string());
                                } else {
                                    mv.is_light = props.has_str(alias, "lightR");
                                    let custom_name =
                                        if let Some(cn) = props.get(alias, "CustomName") {
                                            if let Some(gn) = props.get(alias, "GroupName") {
                                                format!("{gn} {cn}")
                                            } else {
                                                cn.to_string()
                                            }
                                        } else {
                                            "Moveable Object".to_string()
                                        };
                                    it.name = custom_name;
                                    if let Some(gref) = spr.sprite_grid {
                                        let grid = sprites.grid(gref);
                                        let id = grid.get_sprite_index(sref).unwrap_or(0);
                                        let max = grid.get_sprite_count();
                                        if !props.has_str(alias, "ForceSingleItem") {
                                            it.name = format!("{} ({}/{})", it.name, id + 1, max);
                                        } else {
                                            it.name = format!("{} (1/1)", it.name);
                                        }
                                        let r = rand.next_float(0.7, 1.0);
                                        let g = rand.next_float(0.7, 1.0);
                                        let b = rand.next_float(0.7, 1.0);
                                        it.col = [r, g, b, 1.0];
                                        it.color_red = r;
                                        it.color_green = g;
                                        it.color_blue = b;
                                        it.mod_data
                                            .get_or_insert_with(KahluaTable::default)
                                            .rawset(
                                                LuaValue::String("Flatpack".to_string()),
                                                LuaValue::String("true".to_string()),
                                            );
                                    }
                                }
                            }
                        }
                    }
                }
                // `Item.InstanceItem` sets `this.actualWeight = moveable.getActualWeight();`
                // `getActualWeight()` returns 0.0 when `name == fullType` (e.g. `Base.Moveable`),
                // otherwise `Moveable`'s default `actualWeight = 1.0`.
                if moveable_weight_override.is_none() {
                    moveable_weight_override =
                        Some(if it.name == it.full_type { 0.0 } else { 1.0 });
                }
                // Keep the sprite variant for window interactions after applying the shared weight rules.
                if !matches!(it.kind, Kind::BrokenGlass(_)) {
                    it.kind = Kind::Moveable(Box::new(mv));
                }
            }
            _ => {}
        }
        // the setters after the class branch
        it.condition_max = script_int(item, "conditionMax");
        it.set_condition_no_sound(it.condition_max);
        let (aw, _) = script_weight_capacity(item);
        let aw = moveable_weight_override.unwrap_or(aw);
        it.set_actual_weight(aw);
        it.set_weight(aw);
        it.boredom_change = script_float(item, "boredomChange");
        it.stress_change = script_float(item, "stressChange") / 100.0f32;
        it.food_sickness_change = script_int(item, "foodSicknessChange");
        it.unhappy_change = script_float(item, "unhappyChange");
        it.can_stack = script_bool(item, "canStack");
        it.count = script_int(item, "count");
        it.fatigue_change = script_float(item, "fatigueChange") / 100.0f32;
        it.set_replace_on_use(text(item, "replaceOnUse"));
        it.can_be_activated = script_bool(item, "activatedItem");
        it.light_strength = script_float(item, "lightStrength");
        it.torch_cone = script_bool(item, "torchCone");
        it.light_distance = script_int(item, "lightDistance");
        it.torch_dot = script_float(item, "torchDot");
        it.ammo_item = ammo_item;
        it.max_ammo = script_int(item, "maxAmmo");
        if is_detachable_semiauto(&it.full_type) {
            let magazine = script_str(item, "magazineType").filter(|s| is_detachable_magazine(s));
            if item_type != ItemType::Weapon
                || !script_bool(item, "ranged")
                || !script_bool(item, "isAimedFirearm")
                || it.ammo_item.is_none()
                || magazine.is_none()
                || it.max_ammo <= 0
                || !script_bool(item, "haveChamber")
                || script_bool(item, "rackAfterShoot")
                || script_bool(item, "manuallyRemoveSpentRounds")
                || !matches!(script_str(item, "fireMode"), None | Some("Single"))
                || !matches!(
                    script_complex(item, "firemodepossibilities"),
                    None | Some("Single")
                )
                || script_int(item, "projectileCount") != 1
                || item.has_components()
            {
                return Err(unported(format!(
                    "unsupported detachable semiautomatic script ({})",
                    it.full_type
                )));
            }
            it.firearm = Some(FirearmData {
                magazine_type: magazine.unwrap().into(),
                have_chamber: true,
                contains_clip: false,
                round_chambered: false,
                spent_round_chambered: false,
                jammed: false,
            });
        }
        it.is_wet = script_bool(item, "isWet");
        it.wet_cooldown = script_float(item, "wetCooldown");
        it.item_when_dry = text(item, "itemWhenDry");
        // `if (colorRed < 255 || ...) item.setColor(new Color(r / 255.0F, g / 255.0F, b / 255.0F))` (alpha 1, no clamping)
        let (cr, cg, cb) = (
            script_int(item, "colorRed"),
            script_int(item, "colorGreen"),
            script_int(item, "colorBlue"),
        );
        if cr < 255 || cg < 255 || cb < 255 {
            it.col = [
                cr as f32 / 255.0f32,
                cg as f32 / 255.0f32,
                cb as f32 / 255.0f32,
                1.0,
            ];
        }
        it.color_red = cr as f32 / 255.0f32;
        it.color_green = cg as f32 / 255.0f32;
        it.color_blue = cb as f32 / 255.0f32;
        it.remote_range = script_int(item, "remoteRange");
        // Item.InstanceItem applies the general setItemCapacity(this.itemCapacity)
        // *after* the InventoryContainer branch's setItemCapacity(capacity).
        // Stock bags/keyrings therefore retain -1, while their actual bag
        // capacity lives in the nested ItemContainer (and is saved there).
        it.item_capacity = script_int(item, "itemCapacity") as f32;
        it.max_capacity = script_int(item, "maxCapacity");
        // `item.copyModData(this.defaultModData)` (the parameters `DoParam` has no branch for: a number when the value
        // parses as a double, else the text), then `item.setTooltip(this.tooltip)`: `getModData().rawset("Tooltip", tooltip)`
        let mut table = KahluaTable::default();
        for (k, v) in &item.unknown {
            let value = match crate::java::parse_double(crate::java::trim(v)) {
                Some(d) => LuaValue::Number(d),
                None => LuaValue::String(v.clone()),
            };
            table.rawset(LuaValue::String(crate::java::trim(k).to_string()), value);
        }
        if let Some(t) = text(item, "tooltip") {
            table.rawset(LuaValue::String("Tooltip".into()), LuaValue::String(t));
        }
        it.mod_data = Some(table);
        Ok(it)
    }

    /// InventoryItem.setReplaceOnUse
    pub fn set_replace_on_use(&mut self, replace: Option<String>) {
        self.replace_on_use_full_type = module_dot_type(&self.module, replace.as_deref());
        self.replace_on_use = replace;
    }

    /// InventoryItem.setCondition(condition, false) (no sound, the debug cheat off): the condition clamped to
    /// 0..=conditionMax.
    pub fn set_condition_no_sound(&mut self, condition: i32) {
        let condition = condition.max(0).min(self.condition_max);
        self.condition = condition;
        self.broken = condition <= 0;
    }

    /// Shared original stock weapon parameters, also used for the bounded combat path.
    fn script_hand_weapon(item: &Item) -> HandWeaponData {
        let cyclic = script_float(item, "cyclicRateMultiplier");
        let weapon_sprites_by_index = script_complex(item, "weaponspritesbyindex").map(|v| {
            crate::java::split_char(v, ';')
                .into_iter()
                .map(|s| crate::java::trim(s).to_string())
                .collect::<Vec<_>>()
        });
        HandWeaponData {
            max_range: script_float(item, "maxRange"),
            min_range_ranged: 0.0,
            clip_size: script_int(item, "clipSize"),
            min_damage: script_float(item, "minDamage"),
            max_damage: script_float(item, "maxDamage"),
            recoil_delay: script_int(item, "recoilDelay"),
            aiming_time: script_int(item, "aimingTime"),
            reload_time: script_int(item, "reloadTime"),
            hit_chance: script_int(item, "hitChance"),
            min_angle: script_float(item, "minAngle"),
            max_angle: 1.0,
            fire_mode: text(item, "fireMode"),
            cyclic_rate_multiplier: if cyclic > 0.0 { cyclic } else { 0.0 },
            explosion_timer: script_int(item, "explosionTimer"),
            blood_level: 0.0,
            contains_clip: false,
            round_chambered: false,
            is_jammed: false,
            weapon_sprite: text(item, "weaponSprite"),
            min_sight_range: script_float(item, "minSightRange"),
            max_sight_range: script_float(item, "maxSightRange"),
            have_chamber: script_bool(item, "haveChamber"),
            magazine_type: text(item, "magazineType"),
            ranged: script_bool(item, "ranged"),
            weapon_sprites_by_index,
            attachments: Vec::new(),
        }
    }
    pub fn hand_weapon_data(&self, script: &Item) -> Option<HandWeaponData> {
        let mut data = match &self.kind {
            Kind::HandWeapon(data) => (**data).clone(),
            Kind::WindowTool => Self::script_hand_weapon(script),
            _ => return None,
        };
        if let Some(f) = &self.firearm {
            data.contains_clip = f.contains_clip;
            data.round_chambered = f.round_chambered;
            data.is_jammed = f.jammed;
        }
        Some(data)
    }

    /// InventoryItem.setWeight
    pub fn set_weight(&mut self, weight: f32) {
        self.weight = if weight < 0.0 { 0.0 } else { weight };
    }

    /// InventoryItem.setActualWeight
    pub fn set_actual_weight(&mut self, actual_weight: f32) {
        self.actual_weight = if actual_weight < 0.0 {
            0.0
        } else {
            actual_weight
        };
    }

    /// `instanceof Clothing` (includes `AlarmClockClothing`).
    pub fn is_clothing(&self) -> bool {
        matches!(
            self.kind,
            Kind::Clothing(_) | Kind::GeneralClothing(_) | Kind::AlarmClockClothing(_, _)
        )
    }

    /// The `Clothing` fields when this item is a `Clothing` or `AlarmClockClothing`.
    pub fn clothing_data(&self) -> Option<&GeneralClothingData> {
        match &self.kind {
            Kind::GeneralClothing(c) | Kind::AlarmClockClothing(c, _) => Some(c),
            _ => None,
        }
    }

    pub fn clothing(&self) -> Option<&ClothingData> {
        match &self.kind {
            Kind::Clothing(c) => Some(c),
            _ => None,
        }
    }

    pub fn visual(&self) -> Option<&ItemVisual> {
        self.clothing().map(|data| &data.visual)
    }

    /// Mutable `Clothing` fields when this item is a `Clothing` or `AlarmClockClothing`.
    pub fn clothing_data_mut(&mut self) -> Option<&mut GeneralClothingData> {
        match &mut self.kind {
            Kind::GeneralClothing(c) | Kind::AlarmClockClothing(c, _) => Some(c),
            _ => None,
        }
    }

    /// The `AlarmClock` fields when this item is an `AlarmClock` or `AlarmClockClothing`.
    pub fn alarm_data(&self) -> Option<&AlarmClockData> {
        match &self.kind {
            Kind::AlarmClock(a) | Kind::AlarmClockClothing(_, a) => Some(a),
            _ => None,
        }
    }

    /// Mutable `AlarmClock` fields when this item is an `AlarmClock` or `AlarmClockClothing`.
    pub fn alarm_data_mut(&mut self) -> Option<&mut AlarmClockData> {
        match &mut self.kind {
            Kind::AlarmClock(a) | Kind::AlarmClockClothing(_, a) => Some(a),
            _ => None,
        }
    }

    /// zombie.inventory.InventoryItem.getKeyId and `Key.getKeyId`.
    pub fn get_key_id(&self) -> i32 {
        match &self.kind {
            Kind::Key { key_id, .. } => *key_id,
            _ => self.key_id,
        }
    }

    /// `Clothing.getWeight`: lerps `getActualWeight()` toward `weightWet` (or `weight * 1.25`) by `wetness / 100`.
    pub fn clothing_weight(&self, actual_weight: f32) -> Option<f32> {
        if let Some(c) = self.clothing() {
            let wet = if c.weight_wet <= 0.0 {
                actual_weight * 1.25
            } else {
                c.weight_wet
            };
            return Some(pz_math::lerp(actual_weight, wet, c.wetness / 100.0));
        }
        let c = self.clothing_data()?;
        let weight_wet = if c.weight_wet <= 0.0 {
            actual_weight * 1.25f32
        } else {
            c.weight_wet
        };
        Some(pz_math::lerp(
            actual_weight,
            weight_wet,
            c.wetness / 100.0f32,
        ))
    }

    /// InventoryItem.getCategory (`mainCategory` is never set by a script) and the overrides of the classes.
    pub fn category(&self) -> &'static str {
        match self.kind {
            Kind::Key { .. } => "Key",
            Kind::KeyRing { .. } | Kind::Bag { .. } => "Container",
            Kind::Food(_) => "Food",
            Kind::Literature(_) => "Literature",
            Kind::WindowTool => "Weapon",
            Kind::Clothing(_) => "Clothing",
            Kind::GeneralClothing(_) => "Clothing",
            Kind::HandWeapon(_) => "Weapon",
            Kind::WeaponPart(_) => "WeaponPart",
            Kind::AlarmClock(_) | Kind::AlarmClockClothing(_, _) => "AlarmClock",
            Kind::RuntimeKeyRing => "Key Ring",
            _ => "Item",
        }
    }

    /// The simple name of the item's Java class.
    pub fn class_name(&self) -> &'static str {
        match self.kind {
            Kind::Combo => "ComboItem",
            Kind::Key { .. } => "Key",
            Kind::KeyRing { .. } | Kind::Bag { .. } => "InventoryContainer",
            Kind::WindowTool => "HandWeapon",
            Kind::BrokenGlass(_) | Kind::Moveable(_) => "Moveable",
            Kind::Drainable(_) => "DrainableComboItem",
            Kind::Food(_) => "Food",
            Kind::Literature(_) => "Literature",
            Kind::Clothing(_) => "Clothing",
            Kind::GeneralClothing(_) => "Clothing",
            Kind::HandWeapon(_) => "HandWeapon",
            Kind::WeaponPart(_) => "WeaponPart",
            Kind::AlarmClock(_) => "AlarmClock",
            Kind::AlarmClockClothing(_, _) => "AlarmClockClothing",
            Kind::Map(_) => "MapItem",
            Kind::RuntimeKeyRing => "KeyRing",
            Kind::Radio(_, _) => "Radio",
        }
    }

    /// The tags of the item's script as `InventoryItem.getTags()` gives them: a set.
    pub fn tags_of(script: &Item) -> Vec<ResourceLocation> {
        let mut t: Vec<ResourceLocation> = Vec::new();
        for l in &script.tags {
            if !t.contains(l) {
                t.push(l.clone());
            }
        }
        t
    }

    /// InventoryItem.getMaxUses and the DrainableComboItem / WeaponPart overrides: `(int)Math.floor(1.0F / useDelta)`.
    pub fn max_uses(&self) -> i32 {
        match &self.kind {
            Kind::Drainable(d) => f64::from(1.0f32 / d.use_delta).floor() as i32,
            Kind::WeaponPart(wp) => f64::from(1.0f32 / wp.use_delta).floor() as i32,
            _ => 1,
        }
    }

    /// InventoryItem.canEmitLight: a light strength above 0 and, for a `Drainable` (DrainableComboItem, WeaponPart),
    /// uses left.
    pub fn can_emit_light(&self) -> bool {
        if self.light_strength <= 0.0 {
            false
        } else {
            !matches!(self.kind, Kind::Drainable(_) | Kind::WeaponPart(_)) || self.uses > 0
        }
    }

    /// InventoryItem.isEmittingLight
    pub fn is_emitting_light(&self) -> bool {
        if !self.can_emit_light() {
            false
        } else {
            !self.can_be_activated || self.activated
        }
    }

    /// InventoryItem.getCurrentUsesFloat and the DrainableComboItem / WeaponPart overrides.
    pub fn current_uses_float(&self) -> f32 {
        match &self.kind {
            Kind::Drainable(d) => self.uses as f32 * d.use_delta,
            Kind::WeaponPart(wp) => self.uses as f32 * wp.use_delta,
            _ => self.uses as f32 / self.max_uses() as f32,
        }
    }
}
