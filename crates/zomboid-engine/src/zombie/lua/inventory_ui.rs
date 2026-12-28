//! Original Lua inventory windows over a read-only projection of live runtime
//! handles. No item fabrication, loot generation or UI layout reimplementation.
//! The caller remains authoritative for transfers and refreshes the projection.
use super::{exposed_methods::ArrayListObject, lua_manager::LuaManager};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};
#[path = "inventory_timed.rs"]
mod timed;
pub use timed::{EquipmentAction, TimedInventoryRequest};
#[path = "inventory_context.rs"]
mod context_menu;
#[path = "inventory_digital_code.rs"]
mod digital_code;
use crate::se::krka::kahlua::{
    j2se::kahlua_table_impl::KahluaTableImpl as Table,
    vm::{
        coroutine::FrameRef,
        kahlua_thread::KahluaThread,
        kahlua_util::get_class_metatables,
        object::{
            classes, rstr, JavaClass, JavaFunction, Object, TableRef, Throwable, Userdata, R,
        },
    },
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventorySnapshot {
    pub player: usize,
    /// Optional live `"floor"` (`Ground`) container handle for read-only sessions.
    pub floor: Option<usize>,
    pub containers: Vec<InventoryContainer>,
    /// Resident containers may outlive their current interaction range.
    /// Only these external handles are exposed by the current square.
    pub accessible: Vec<usize>,
    pub items: Vec<InventoryItem>,
    pub square: Option<(i32, i32, i32)>,
    /// Actual character coordinates, including sub-tile motion.
    pub position: Option<[f32; 3]>,
    pub max_weight: i32,
    /// Original perk IDs and live player levels; absent perk entries are 0.
    pub perk_levels: HashMap<String, i32>,
    pub timed: InventoryTiming,
    pub context: InventoryContext,
}
/// Projected character state used by the original right-click menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryContext {
    pub body_parts: Vec<InventoryBodyPart>,
    pub primary_hand: Option<usize>,
    pub secondary_hand: Option<usize>,
    pub worn: Vec<(String, usize)>,
    pub illiterate: bool,
    pub inventive: bool,
    pub food_eaten: i32,
    pub thirst: f32,
    pub aiming: bool,
    pub disorganized: bool,
    /// None when square lighting has not been projected.
    pub too_dark_to_read: Option<bool>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InventoryBodyPart {
    pub scratched: bool,
    pub deep_wounded: bool,
    pub bitten: bool,
    pub stitched: bool,
    pub bleeding: bool,
    pub bandaged: bool,
    pub burnt: bool,
    pub fracture_time: f32,
    pub splint_factor: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryItemContext {
    pub can_be_activated: bool,
    pub max_ammo: i32,
    pub replace_on_use: Option<String>,
    pub can_be_write: bool,
    pub model_index: i32,
    pub current_uses_float: f32,
}
/// Live inputs to ISInventoryTransferAction:new / ISBaseTimedAction:adjustMaxTime.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InventoryTiming {
    pub dextrous: bool,
    pub all_thumbs: bool,
    pub unhappy: i32,
    pub drunk: i32,
    pub hand_pain: f32,
    pub time_modifier: f32,
}
impl InventoryTiming {
    /// ISBaseTimedAction.adjustMaxTime, in original Lua double operation order.
    pub fn adjust_max_time(self, mut t: f64) -> Result<f64, String> {
        if !t.is_finite()
            || t < 0.0
            || !self.hand_pain.is_finite()
            || self.hand_pain < 0.0
            || !self.time_modifier.is_finite()
            || self.time_modifier <= 0.0
            || !(0..=4).contains(&self.unhappy)
            || !(0..=4).contains(&self.drunk)
        {
            return Err("invalid timed action duration inputs".into());
        }
        if t > 1.0 {
            t *= 1.0 + f64::from(self.unhappy) / 4.0;
            t *= 1.0 + f64::from(self.drunk) / 4.0;
            t *= 1.0 + f64::from(self.hand_pain) / 300.0;
            t *= f64::from(self.time_modifier);
        }
        if !t.is_finite() || t > i32::MAX as f64 {
            return Err("timed action duration overflow".into());
        }
        Ok(t)
    }
}
impl Default for InventoryTiming {
    fn default() -> Self {
        Self {
            dextrous: false,
            all_thumbs: false,
            unhappy: 0,
            drunk: 0,
            hand_pain: 0.0,
            time_modifier: 1.0,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryContainer {
    pub handle: usize,
    pub type_name: String,
    pub capacity: i32,
    pub effective_capacity: i32,
    pub weight: f32,
    pub contents_weight: f32,
    pub items: Vec<usize>,
    pub only_accept_category: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryItem {
    pub handle: usize,
    pub id: i32,
    pub full_type: String,
    pub name: String,
    pub category: String,
    pub display_category: Option<String>,
    /// Original texture name, e.g. Item_NailsBox, not a generated icon.
    pub icon: Option<String>,
    pub weight: f32,
    pub actual_weight: f32,
    pub base_weight: f32,
    pub condition: i32,
    pub condition_max: i32,
    pub favorite: bool,
    pub literature: bool,
    pub key_id: Option<i32>,
    pub key_ring: Option<usize>,
    pub key_is_padlock: bool,
    pub key_is_digital_padlock: bool,
    pub window_tool: bool,
    pub hand_equip_eligible: bool,
    pub wear_location: Option<String>,
    pub clothing_wetness: Option<f32>,
    pub clothing_world_render: bool,
    pub tool_head: Option<(i32, i32, i32)>,
    pub broken_glass: Option<u8>,
    pub literature_data: Option<InventoryLiterature>,
    pub food: Option<InventoryFood>,
    pub fluid: Option<InventoryFluid>,
    /// Only canonical customName metadata is allowed by the saved importer.
    pub mod_data_custom_name: Option<String>,
    pub hidden: bool,
    pub tags: Vec<String>,
    pub context: InventoryItemContext,
}
/// Live component snapshot, not script defaults.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryFluid {
    pub capacity: f32,
    pub amount: f32,
    pub raw_amount: f32,
    pub filled_ratio: f32,
    pub fluid_type: Option<String>,
    pub container_name: String,
    pub custom_drink_sound: String,
    pub eligible: bool,
    pub can_player_empty: bool,
    pub eat_type: Option<String>,
    pub custom_context_menu: Option<String>,
    pub opening_recipe: Option<String>,
    pub fluid_mask: Option<String>,
    pub color_mask: Option<String>,
}
/// Live Food getter values, not script defaults after a partial meal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryFood {
    pub base_hunger: f32,
    pub hung_change: f32,
    pub hunger_change: f32,
    pub thirst_change: f32,
    pub unhappy_change: f32,
    pub boredom_change: f32,
    pub endurance_change: f32,
    pub stress_change: f32,
    pub fatigue_change: f32,
    pub heat: f32,
    pub age: f32,
    pub cooking_time: f32,
    pub minutes_to_cook: f32,
    pub minutes_to_burn: f32,
    pub calories: f32,
    pub carbohydrates: f32,
    pub proteins: f32,
    pub lipids: f32,
    pub current_uses_float: f32,
    pub frozen: bool,
    pub tainted: bool,
    pub cooked: bool,
    pub burnt: bool,
    pub cookable: bool,
    pub rotten: bool,
    pub fresh: bool,
    pub dangerous_uncooked: bool,
    pub good_hot: bool,
    pub bad_cold: bool,
    pub eligible: bool,
    /// Core Eat(false) scope, including simple food whose UI action may use utensils.
    pub ordinary: bool,
    pub packaged: bool,
    pub nutritionist: bool,
    pub label_illiterate: bool,
    pub label_too_dark: Option<bool>,
    pub eat_type: Option<String>,
    pub custom_eat_sound: Option<String>,
    /// Script translation key suffix, translated by getCustomMenuOption.
    pub custom_context_menu: Option<String>,
    pub opening_recipe: Option<String>,
    pub herbalist_type: Option<String>,
    pub eat_time: i32,
    pub require_in_hand_or_inventory: Option<Vec<String>>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InventoryLiterature {
    pub skill_trained: String,
    pub lvl_skill_trained: i32,
    pub num_levels_trained: i32,
    pub number_of_pages: i32,
    pub learned_recipes: Option<Vec<String>>,
    /// Literature.DoTooltip reads the character's readBooks entry. None
    /// means that the character's reading state has not been projected.
    pub tooltip_read_pages: Option<i32>,
}
#[derive(Clone, Copy, Debug)]
pub struct InventoryRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferRequest {
    pub item: usize,
    pub source: usize,
    pub destination: usize,
}

/// The local player's IsoObject highlight fields for an exposed furniture
/// parent. World rendering may consume these by container handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContainerHighlight {
    pub highlighted: bool,
    pub render_once: bool,
    pub color: [f32; 4],
    pub outline: bool,
    pub outline_attached: bool,
    pub outline_abgr: u32,
}
impl Default for ContainerHighlight {
    fn default() -> Self {
        Self {
            highlighted: false,
            render_once: false,
            color: [0.9, 1.0, 0.0, 1.0],
            outline: false,
            outline_attached: false,
            outline_abgr: u32::MAX,
        }
    }
}

// These classes are missing from the boot-only exposer table. Register their
// metatables in this inventory session, without changing measured global boot.
static ITEM: JavaClass = JavaClass {
    name: "zombie.inventory.InventoryItem",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static WORN_ITEMS: JavaClass = JavaClass {
    name: "zombie.characters.WornItems.WornItems",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static WORN_ITEM: JavaClass = JavaClass {
    name: "zombie.characters.WornItems.WornItem",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static CONTAINER: JavaClass = JavaClass {
    name: "zombie.inventory.ItemContainer",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static PLAYER: JavaClass = JavaClass {
    name: "zombie.characters.IsoPlayer",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static CELL: JavaClass = JavaClass {
    name: "zombie.iso.IsoCell",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static SQUARE: JavaClass = JavaClass {
    name: "zombie.iso.IsoGridSquare",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static PARENT: JavaClass = JavaClass {
    name: "zombie.iso.IsoObject",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static SCRIPT_ITEM: JavaClass = JavaClass {
    name: "zombie.scripting.objects.Item",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static BODY_DAMAGE: JavaClass = JavaClass {
    name: "zombie.characters.BodyDamage.BodyDamage",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static BODY_PART: JavaClass = JavaClass {
    name: "zombie.characters.BodyDamage.BodyPart",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static MOODLES: JavaClass = JavaClass {
    name: "zombie.characters.Moodles.Moodles",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static MOODLE_TYPE: JavaClass = JavaClass {
    name: "zombie.scripting.objects.MoodleType",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static ITEM_TYPE: JavaClass = JavaClass {
    name: "zombie.scripting.objects.ItemType",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static COMPONENT_TYPE: JavaClass = JavaClass {
    name: "zombie.entity.ComponentType",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static FLUID_CONTAINER: JavaClass = JavaClass {
    name: "zombie.entity.components.fluids.FluidContainer",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static FLUID_PROPERTIES: JavaClass = JavaClass {
    name: "zombie.entity.components.fluids.SealedFluidProperties",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static FLUID: JavaClass = JavaClass {
    name: "zombie.entity.components.fluids.Fluid",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static FLUID_CATEGORY: JavaClass = JavaClass {
    name: "zombie.entity.components.fluids.FluidCategory",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static FLUID_TYPE: JavaClass = JavaClass {
    name: "zombie.entity.components.fluids.FluidType",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static STATS: JavaClass = JavaClass {
    name: "zombie.characters.Stats",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static CHARACTER_STAT: JavaClass = JavaClass {
    name: "zombie.characters.CharacterStat",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
const FLOOR: usize = usize::MAX;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum Kind {
    WornItems,
    WornItem(usize),
    Item(usize),
    Container(usize),
    Player,
    Cell,
    Square,
    Parent(usize),
    ScriptItem(usize),
    BodyDamage,
    BodyPart(usize),
    Moodles,
    Stats,
    FluidContainer(usize),
    FluidProperties(usize),
    FluidWater,
    FluidCarbonatedWater,
    FluidBleach,
    FluidTaintedWater,
}
impl Kind {
    fn class(self) -> &'static JavaClass {
        match self {
            Self::WornItems => &WORN_ITEMS,
            Self::WornItem(_) => &WORN_ITEM,
            Self::Item(_) => &ITEM,
            Self::Container(_) => &CONTAINER,
            Self::Player => &PLAYER,
            Self::Cell => &CELL,
            Self::Square => &SQUARE,
            Self::Parent(_) => &PARENT,
            Self::ScriptItem(_) => &SCRIPT_ITEM,
            Self::BodyDamage => &BODY_DAMAGE,
            Self::BodyPart(_) => &BODY_PART,
            Self::Moodles => &MOODLES,
            Self::Stats => &STATS,
            Self::FluidContainer(_) => &FLUID_CONTAINER,
            Self::FluidProperties(_) => &FLUID_PROPERTIES,
            Self::FluidWater
            | Self::FluidCarbonatedWater
            | Self::FluidBleach
            | Self::FluidTaintedWater => &FLUID,
        }
    }
}
struct Proxy {
    kind: Kind,
    state: Weak<RefCell<State>>,
}
impl Userdata for Proxy {
    fn class(&self) -> &'static JavaClass {
        self.kind.class()
    }
    fn java_to_string(&self) -> String {
        format!("{} {:?}", self.class().name, self.kind)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
#[derive(Default)]
struct State {
    snapshot: Option<InventorySnapshot>,
    proxies: HashMap<Kind, Object>,
    dirty: HashSet<usize>,
    inv_dirty: bool,
    pages: Option<[Object; 2]>,
    requests: Vec<TransferRequest>,
    nullify_aiming_requested: bool,
    modifiers: [bool; 3],
    select_all_key: bool,
    selecting_all: bool,
    // Core.displayCursor defaults true (Core.java:358).
    display_cursor: Option<bool>,
    highlights: HashMap<usize, ContainerHighlight>,
    timed: timed::State,
    removed_since_refresh: bool,
    window_menu_selection: Option<usize>,
    code_dialog: Option<Object>,
    code_result: Option<i32>,
}
impl State {
    fn snapshot(&self) -> R<&InventorySnapshot> {
        self.snapshot
            .as_ref()
            .ok_or_else(|| Throwable::runtime("inventory snapshot unavailable"))
    }
    fn item(&self, id: usize) -> R<&InventoryItem> {
        self.snapshot()?
            .items
            .iter()
            .find(|i| i.handle == id)
            .ok_or_else(|| Throwable::runtime(format!("stale inventory item {id}")))
    }
    fn container(&self, id: usize) -> R<&InventoryContainer> {
        self.snapshot()?
            .containers
            .iter()
            .find(|c| c.handle == id)
            .ok_or_else(|| Throwable::runtime(format!("stale inventory container {id}")))
    }
    fn owner(&self, id: usize) -> R<usize> {
        self.snapshot()?
            .containers
            .iter()
            .find(|c| c.items.contains(&id))
            .map(|c| c.handle)
            .ok_or_else(|| Throwable::runtime(format!("no live owner of item {id}")))
    }
    fn containing_item(&self, c: usize) -> R<Option<usize>> {
        Ok(self
            .snapshot()?
            .items
            .iter()
            .find(|i| i.key_ring == Some(c))
            .map(|i| i.handle))
    }
    fn outermost_container(&self, mut c: usize) -> R<usize> {
        let mut seen = HashSet::new();
        while let Some(i) = self.containing_item(c)? {
            if !seen.insert(c) {
                return Err(unsupported("cyclic inventory snapshot"));
            }
            c = self.owner(i)?;
        }
        Ok(c)
    }
    fn recursive_items(&self, c: usize) -> R<Vec<usize>> {
        let mut pending = vec![c];
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        while let Some(c) = pending.pop() {
            if !seen.insert(c) {
                return Err(unsupported("cyclic inventory snapshot"));
            }
            let container = self.container(c)?;
            result.extend(&container.items);
            for &id in container.items.iter().rev() {
                if let Some(inner) = self.item(id)?.key_ring {
                    pending.push(inner);
                }
            }
        }
        Ok(result)
    }
    fn proxy(&self, kind: Kind) -> R<Object> {
        self.proxies
            .get(&kind)
            .cloned()
            .ok_or_else(|| Throwable::runtime(format!("missing inventory proxy {kind:?}")))
    }
}
fn proxy_kind(o: &Object) -> Option<Kind> {
    if let Object::Userdata(u) = o {
        u.as_any().downcast_ref::<Proxy>().map(|p| p.kind)
    } else {
        None
    }
}
/// Generic DrawItemIcon can use this original texture identifier.
pub fn item_icon(value: &Object) -> Option<String> {
    let Object::Userdata(u) = value else {
        return None;
    };
    let p = u.as_any().downcast_ref::<Proxy>()?;
    let Kind::Item(id) = p.kind else {
        return None;
    };
    p.state.upgrade()?.borrow().item(id).ok()?.icon.clone()
}
type Callback = dyn Fn(&mut KahluaThread, &FrameRef, i32) -> R<i32>;
struct HostFn {
    name: String,
    call: Box<Callback>,
}
impl JavaFunction for HostFn {
    fn class(&self) -> &'static JavaClass {
        &classes::OBJECT
    }
    fn java_to_string(&self) -> String {
        self.name.clone()
    }
    fn call(&self, t: &mut KahluaThread, f: &FrameRef, n: i32) -> R<i32> {
        (self.call)(t, f, n)
    }
}
fn function(
    name: &str,
    f: impl Fn(&mut KahluaThread, &FrameRef, i32) -> R<i32> + 'static,
) -> Object {
    Object::Function(Rc::new(HostFn {
        name: name.into(),
        call: Box::new(f),
    }))
}
fn unsupported(name: &str) -> Throwable {
    Throwable::runtime(format!("not ported: inventory UI {name}"))
}
fn str_obj(o: &Object) -> R<String> {
    if let Object::String(s) = o {
        Ok(rstr(s))
    } else {
        Err(Throwable::runtime("expected string"))
    }
}
fn num_obj(o: &Object) -> R<f64> {
    if let Object::Number(n) = o {
        Ok(*n)
    } else {
        Err(Throwable::runtime("expected number"))
    }
}
fn boolean(o: &Object) -> R<bool> {
    if let Object::Boolean(v) = o {
        Ok(*v)
    } else {
        Err(Throwable::runtime("expected boolean"))
    }
}
fn list(items: Vec<Object>) -> Object {
    Object::Userdata(Rc::new(ArrayListObject(RefCell::new(items))))
}
fn number(n: impl Into<f64>) -> Object {
    Object::Number(n.into())
}
fn option_text(v: &Option<String>) -> Object {
    v.as_deref().map(Object::str).unwrap_or(Object::Nil)
}
fn get(env: &TableRef, name: &str) -> R<Object> {
    Table::rawget(env, &Object::str(name))
}
fn put(env: &TableRef, name: &str, value: Object) {
    Table::rawset(env, Object::str(name), value);
}
fn invoke(t: &mut KahluaThread, obj: &Object, method: &str, args: &[Object]) -> R<Object> {
    let f = t.tableget(obj, &Object::str(method))?;
    if f.is_nil() {
        return Err(unsupported(method));
    }
    let mut all = vec![obj.clone()];
    all.extend_from_slice(args);
    let result = t.pcall_args(&f, &all)?;
    if !matches!(result.first(), Some(Object::Boolean(true))) {
        return Err(Throwable::runtime(format!(
            "inventory {method}: {}\n{}",
            result
                .get(1)
                .map(Object::java_to_string)
                .unwrap_or_default(),
            result
                .get(2)
                .map(Object::java_to_string)
                .unwrap_or_default()
        )));
    }
    Ok(result.get(1).cloned().unwrap_or_default())
}
fn add_proxy(state: &Rc<RefCell<State>>, kind: Kind) {
    state.borrow_mut().proxies.entry(kind).or_insert_with(|| {
        Object::Userdata(Rc::new(Proxy {
            kind,
            state: Rc::downgrade(state),
        }))
    });
}
fn registry_id(value: &Object) -> R<String> {
    if let Object::Userdata(u) = value {
        if let Some(v) = u.as_any().downcast_ref::<super::exposer::JavaObject>() {
            return Ok(v.id.to_ascii_lowercase());
        }
    }
    Err(unsupported("unknown registry argument"))
}

fn script_text(script: &crate::zombie::scripting::item::Item, name: &str) -> R<Object> {
    match script.get(name) {
        Some(crate::zombie::scripting::item::Value::Str(v)) => Ok(option_text(v)),
        _ => Err(unsupported(&format!("missing script string {name}"))),
    }
}
fn script_bool(script: &crate::zombie::scripting::item::Item, name: &str) -> R<Object> {
    match script.get(name) {
        Some(crate::zombie::scripting::item::Value::Bool(v)) => Ok(Object::Boolean(*v)),
        _ => Err(unsupported(&format!("missing script boolean {name}"))),
    }
}
/// Item.InstanceItem copies these fields from the original script. The
/// admitted live item scope excludes custom component/media/visual modData.
fn context_item(
    script: &crate::zombie::scripting::item::Item,
    item: &InventoryItem,
    method: &str,
    arg: &Object,
) -> R<Object> {
    match method {
        "isCanBandage" => script_bool(script, "canBandage"),
        "getMakeUpType" => script_text(script, "makeUpType"),
        "isTrap" => script_bool(script, "trap"),
        "isRemoteController" => script_bool(script, "remoteController"),
        "isTwoHandWeapon" => script_bool(script, "twoHandWeapon"),
        "isRequiresEquippedBothHands" => script_bool(script, "requiresEquippedBothHands"),
        "getClothingItemExtra" | "getClothingItemExtraOption" => Ok(script
            .unported
            .iter()
            .rev()
            .find(|(k, _)| {
                k == if method == "getClothingItemExtra" {
                    "clothingitemextra"
                } else {
                    "clothingitemextraoption"
                }
            })
            .map(|(_, v)| list(v.split_terminator(';').map(Object::str).collect()))
            .unwrap_or(Object::Nil)),
        "getWorldStaticItem" => {
            if item.context.model_index >= 0 {
                if let Some((_, v)) = script
                    .unported
                    .iter()
                    .rev()
                    .find(|(k, _)| k == "worldstaticmodelsbyindex")
                {
                    if let Some(model) = v
                        .split_terminator(';')
                        .nth(item.context.model_index as usize)
                    {
                        return Ok(Object::str(model.trim()));
                    }
                }
            }
            script_text(script, "worldStaticModel")
        }
        "hasComponent" => {
            let Object::Userdata(u) = arg else {
                return Err(unsupported("ComponentType argument"));
            };
            let e = u
                .as_any()
                .downcast_ref::<super::exposer::JavaEnum>()
                .ok_or_else(|| unsupported("ComponentType enum"))?;
            if e.class.name != "zombie.entity.ComponentType" {
                return Err(unsupported("ComponentType class"));
            }
            if item.fluid.is_some() {
                return Ok(Object::Boolean(e.name == "FluidContainer"));
            }
            if item.tool_head.is_some() {
                return Ok(Object::Boolean(matches!(e.name, "Attributes" | "Script")));
            }
            if !script.components.is_empty() {
                return Err(unsupported("live item component projection"));
            }
            Ok(Object::Boolean(false))
        }
        _ => Err(unsupported(method)),
    }
}
/// CraftRecipe.canResearch, restricted to the fresh LocalPlayer's empty
/// known-recipes set and the live skill/Inventive trait projection.
fn can_research(
    recipe: &crate::zombie::scripting::entity::components::crafting::craft_recipe::CraftRecipe,
    snapshot: &InventorySnapshot,
    blacklist_known: bool,
) -> R<bool> {
    let mut recipe = recipe.clone();
    if blacklist_known && !recipe.need_to_be_learn {
        return Ok(false);
    }
    if !recipe.can_be_researched() {
        return Ok(false);
    }
    if recipe.can_always_be_researched() {
        return Ok(true);
    }
    let level = (recipe.get_research_skill_level()
        - if snapshot.context.inventive { 2 } else { 0 })
    .clamp(0, 10);
    if level < 1 {
        return Ok(true);
    }
    let has = |perk: &str| {
        snapshot
            .perk_levels
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(perk))
            .map_or(0, |(_, v)| *v)
            >= level
    };
    if !recipe.research_all.is_empty() {
        return Ok(recipe.research_all.iter().all(|p| has(p)));
    }
    if recipe.research_any.iter().any(|p| has(p))
        || recipe.skill_required.iter().flatten().any(|s| has(s.perk))
    {
        return Ok(true);
    }
    if recipe.research_any.is_empty() && recipe.skill_required.as_ref().is_none_or(Vec::is_empty) {
        if recipe.auto_learn_any.iter().flatten().any(|s| has(s.perk)) {
            return Ok(true);
        }
        if let Some(all) = recipe.auto_learn_all.as_ref().filter(|v| !v.is_empty()) {
            // Java canResearch uses getAutoLearnAnySkill(index) here,
            // despite counting AutoLearnAll. Do not silently repair it.
            let any = recipe
                .auto_learn_any
                .as_ref()
                .ok_or_else(|| unsupported("research AutoLearnAll/Any mismatch"))?;
            if any.len() < all.len() {
                return Err(unsupported("research AutoLearnAll/Any index"));
            }
            return Ok(any[..all.len()].iter().all(|s| has(s.perk)));
        }
    }
    Ok(false)
}

fn explicit_research_names(script: &crate::zombie::scripting::item::Item) -> Vec<String> {
    let mut names = Vec::new();
    for (_, v) in script
        .unported
        .iter()
        .filter(|(k, _)| k == "researchablerecipes")
    {
        for name in v.split_terminator(';').map(str::trim) {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

fn research_recipes(
    shared: &crate::zombie::game_window::Shared,
    script: &crate::zombie::scripting::item::Item,
    snapshot: &InventorySnapshot,
    blacklist_known: bool,
) -> R<Object> {
    let mut names = explicit_research_names(script);
    // Item.getResearchableRecipes adds the direct extra/cleaned item lists.
    for (_, value) in script
        .unported
        .iter()
        .filter(|(k, _)| k == "clothingitemextra" || k == "itemaftercleaning")
    {
        for full in value.split_terminator(';').map(str::trim) {
            if let Some(index) = shared.item_by_full_type.get(full) {
                for name in explicit_research_names(&shared.scripts.items[*index]) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
    }
    let recipe_index = shared.scripts.craft_recipe_index();
    let mut result = Vec::new();
    for name in names {
        let Some(full) = shared.scripts.get_script(&recipe_index, &name) else {
            // The Java lookup also falls back to entity recipe components;
            // those are not loaded in the Rust ScriptManager.
            return Err(unsupported(&format!("research recipe lookup {name}")));
        };
        let recipe = shared
            .scripts
            .craft_recipes
            .iter()
            .find(|r| format!("{}.{}", r.module, r.script_object_name) == full)
            .ok_or_else(|| unsupported("loaded research recipe missing"))?;
        if can_research(recipe, snapshot, blacklist_known)? {
            result.push(Object::str(
                recipe.name.as_deref().unwrap_or(&recipe.script_object_name),
            ));
        }
    }
    Ok(list(result))
}
const BODY_PART_CLASS: &str = "zombie.characters.BodyDamage.BodyPartType";
const BODY_PART_NAMES: [&str; 18] = [
    "Hand_L",
    "Hand_R",
    "ForeArm_L",
    "ForeArm_R",
    "UpperArm_L",
    "UpperArm_R",
    "Torso_Upper",
    "Torso_Lower",
    "Head",
    "Neck",
    "Groin",
    "UpperLeg_L",
    "UpperLeg_R",
    "LowerLeg_L",
    "LowerLeg_R",
    "Foot_L",
    "Foot_R",
    "MAX",
];
const BODY_PART_LABELS: [&str; 18] = [
    "IGUI_health_Left_Hand",
    "IGUI_health_Right_Hand",
    "IGUI_health_Left_Forearm",
    "IGUI_health_Right_Forearm",
    "IGUI_health_Left_Upper_Arm",
    "IGUI_health_Right_Upper_Arm",
    "IGUI_health_Upper_Torso",
    "IGUI_health_Lower_Torso",
    "IGUI_health_Head",
    "IGUI_health_Neck",
    "IGUI_health_Groin",
    "IGUI_health_Left_Thigh",
    "IGUI_health_Right_Thigh",
    "IGUI_health_Left_Shin",
    "IGUI_health_Right_Shin",
    "IGUI_health_Left_Foot",
    "IGUI_health_Right_Foot",
    "IGUI_health_Unknown_Body_Part",
];
fn body_part_index(value: &Object) -> R<usize> {
    let Object::Userdata(u) = value else {
        return Err(unsupported("BodyPartType argument"));
    };
    let e = u
        .as_any()
        .downcast_ref::<super::exposer::JavaEnum>()
        .ok_or_else(|| unsupported("BodyPartType enum"))?;
    if e.class.name != BODY_PART_CLASS || !(0..18).contains(&e.ordinal) {
        return Err(unsupported("BodyPartType receiver"));
    }
    Ok(e.ordinal as usize)
}
fn body_part_enum(statics: &super::exposer::JavaStatics, index: usize) -> R<Object> {
    let name = BODY_PART_NAMES
        .get(index)
        .ok_or_else(|| unsupported("BodyPartType index"))?;
    let value = statics.field(BODY_PART_CLASS, name);
    if value.is_nil() {
        return Err(unsupported("BodyPartType constant unavailable"));
    }
    Ok(value)
}
fn install_body_part_type(manager: &mut LuaManager, state: &Rc<RefCell<State>>) -> R<()> {
    let Object::Table(class) = get(&manager.env, "BodyPartType")? else {
        return Err(unsupported("BodyPartType class table"));
    };
    for name in ["ToIndex", "FromIndex", "getDisplayName"] {
        let old = get(&class, name)?;
        let weak = Rc::downgrade(state);
        let statics = Rc::downgrade(&manager.statics);
        put(
            &class,
            name,
            function(name, move |thread, cf, n| {
                if !weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                    return cf.push(thread.call_args(&old, &args)?);
                }
                if n != 1 {
                    return Err(unsupported(name));
                }
                let arg = cf.get(0);
                match name {
                    "ToIndex" => cf.push(number(if arg.is_nil() {
                        0
                    } else {
                        body_part_index(&arg)? as i32
                    })),
                    "FromIndex" => {
                        let i = num_obj(&arg)? as i32;
                        let statics = statics
                            .upgrade()
                            .ok_or_else(|| unsupported("BodyPartType runtime"))?;
                        cf.push(body_part_enum(
                            &statics,
                            if (0..17).contains(&i) { i as usize } else { 17 },
                        )?)
                    }
                    "getDisplayName" => {
                        let index = if arg.is_nil() {
                            17
                        } else {
                            body_part_index(&arg)?
                        };
                        let env = thread.get_environment();
                        let f = get(&env, "getText")?;
                        cf.push(thread.call_args(&f, &[Object::str(BODY_PART_LABELS[index])])?)
                    }
                    _ => unreachable!(),
                }
            }),
        );
    }
    Ok(())
}

/// RecipeManager.getEvolvedRecipe:493-518: no matching base/result is a
/// complete original negative branch, independent of cooking ingredients.
/// The shared ScriptManager retains all vanilla evolvedrecipe bucket bodies.
/// Reject actual matching recipes until their ingredient logic is ported.
fn install_evolved_recipe_query(manager: &mut LuaManager, state: &Rc<RefCell<State>>) -> R<()> {
    let class = match get(&manager.env, "RecipeManager")? {
        Object::Table(t) => t,
        Object::Nil => manager.platform.new_table(),
        _ => return Err(unsupported("RecipeManager class table")),
    };
    let old = get(&class, "getEvolvedRecipe")?;
    let weak = Rc::downgrade(state);
    let statics = Rc::downgrade(&manager.statics);
    put(
        &class,
        "getEvolvedRecipe",
        function("RecipeManager.getEvolvedRecipe", move |thread, cf, n| {
            let Some(state) = weak.upgrade().filter(|s| s.borrow().snapshot.is_some()) else {
                let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                return cf.push(thread.call_args(&old, &args)?);
            };
            if n != 4 || proxy_kind(&cf.get(1)) != Some(Kind::Player) {
                return Err(unsupported("evolved recipe arguments"));
            }
            let Some(Kind::Item(id)) = proxy_kind(&cf.get(0)) else {
                return Err(unsupported("evolved recipe item"));
            };
            let full_type = state.borrow().item(id)?.full_type.clone();
            let statics = statics
                .upgrade()
                .ok_or_else(|| unsupported("evolved recipe runtime"))?;
            let client = statics
                .state
                .client
                .borrow()
                .clone()
                .ok_or_else(|| unsupported("evolved recipe client"))?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| unsupported("evolved recipe scripts"))?;
            let bodies = shared.scripts.bucket_scripts("evolvedrecipe");
            if bodies.is_empty() {
                return Err(unsupported("evolved recipe bucket unavailable"));
            }
            for (_, body) in bodies {
                // EvolvedRecipe.Load parses BaseItem and ResultItem literally.
                let block = crate::zombie::scripting::script_parser::parse(&body);
                let recipe = block
                    .children
                    .first()
                    .ok_or_else(|| unsupported("evolved recipe script body"))?;
                for key in ["BaseItem", "ResultItem"] {
                    if recipe
                        .get_value(key)
                        .is_some_and(|v| v.get_value().trim() == full_type)
                    {
                        return Err(unsupported(&format!(
                            "evolved recipe ingredients for {full_type}"
                        )));
                    }
                }
            }
            cf.push(list(Vec::new()))
        }),
    );
    put(&manager.env, "RecipeManager", Object::Table(class));
    Ok(())
}

pub struct InventoryUi {
    state: Rc<RefCell<State>>,
}
impl InventoryUi {
    /// Call after original shared/client script boot (LuaManager::init_after
    /// plus load_dir_base). Existing script classes and UI rendering stay intact.
    pub fn install(manager: &mut LuaManager) -> R<Self> {
        let state = Rc::new(RefCell::new(State::default()));
        for kind in [
            Kind::Player,
            Kind::Cell,
            Kind::Square,
            Kind::Container(FLOOR),
        ] {
            add_proxy(&state, kind);
        }
        let metas = get_class_metatables(&manager.env)?;
        // The fresh LocalPlayer has an empty knownRecipes list. Java
        // ArrayList.containsAll(empty) is true; nonempty recipe lists fail.
        // General non-string collections remain with the original exposer.
        let list_class = super::exposer::class_named("java.util.ArrayList");
        let Object::Table(list_meta) =
            Table::rawget(&metas, &manager.platform.class_object(list_class))?
        else {
            return Err(unsupported("ArrayList metatable"));
        };
        let Object::Table(list_index) = get(&list_meta, "__index")? else {
            return Err(unsupported("ArrayList method table"));
        };
        let old_contains_all = get(&list_index, "containsAll")?;
        let weak = Rc::downgrade(&state);
        put(
            &list_index,
            "containsAll",
            function("ArrayList.containsAll", move |thread, cf, n| {
                if !weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                    return cf.push(thread.call_args(&old_contains_all, &args)?);
                }
                let (Object::Userdata(a), Object::Userdata(b)) = (cf.get(0), cf.get(1)) else {
                    return Err(unsupported("ArrayList.containsAll arguments"));
                };
                let a = a
                    .as_any()
                    .downcast_ref::<ArrayListObject>()
                    .ok_or_else(|| unsupported("containsAll receiver"))?;
                let b = b
                    .as_any()
                    .downcast_ref::<ArrayListObject>()
                    .ok_or_else(|| unsupported("containsAll collection"))?;
                let a = a.0.borrow();
                let b = b.0.borrow();
                if n != 2
                    || a.iter()
                        .chain(b.iter())
                        .any(|v| !matches!(v, Object::String(_)))
                {
                    return Err(unsupported("containsAll non-recipe collection"));
                }
                let yes = b.iter().all(|x| {
                    a.iter()
                        .any(|y| matches!((x,y), (Object::String(x),Object::String(y)) if x == y))
                });
                cf.push(Object::Boolean(yes))
            }),
        );
        // Core.java:371,743: gameMode defaults to Sandbox, even when the
        // selected sandbox preset is Apocalypse. This session is single-player
        // Sandbox only. Keep the measured exposer unchanged outside this VM
        // and defer to its previous method until the live projection exists.
        let core_class = super::exposer::class_named("zombie.core.Core");
        let Object::Table(meta) =
            Table::rawget(&metas, &manager.platform.class_object(core_class))?
        else {
            return Err(unsupported("Core metatable"));
        };
        let Object::Table(index) = get(&meta, "__index")? else {
            return Err(unsupported("Core method table"));
        };
        let old_mode = get(&index, "getGameMode")?;
        let weak = Rc::downgrade(&state);
        put(
            &index,
            "getGameMode",
            function("Core.getGameMode", move |thread, cf, n| {
                if n != 1 || !super::exposer::is_instance(&cf.get(0), core_class) {
                    return Err(unsupported("Core.getGameMode receiver"));
                }
                if weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    cf.push(Object::str("Sandbox"))
                } else {
                    cf.push(thread.call_args(&old_mode, &[cf.get(0)])?)
                }
            }),
        );
        // zombie.core.Core.setIsSelectingAll/isSelectingAll:4081-4086.
        // The boolean field defaults false and is changed by the original
        // ISInventoryPane:update according to Ctrl and the current selection.
        for name in ["setIsSelectingAll", "isSelectingAll"] {
            let old = get(&index, name)?;
            let weak = Rc::downgrade(&state);
            put(
                &index,
                name,
                function(name, move |thread, cf, n| {
                    let Some(state) = weak.upgrade().filter(|s| s.borrow().snapshot.is_some())
                    else {
                        let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                        if name == "setIsSelectingAll" {
                            thread.call_args(&old, &args)?;
                            return Ok(0);
                        }
                        return cf.push(thread.call_args(&old, &args)?);
                    };
                    if !super::exposer::is_instance(&cf.get(0), core_class) {
                        return Err(unsupported(name));
                    }
                    match (name, n) {
                        ("setIsSelectingAll", 2) => {
                            state.borrow_mut().selecting_all = boolean(&cf.get(1))?;
                            Ok(0)
                        }
                        ("isSelectingAll", 1) => {
                            cf.push(Object::Boolean(state.borrow().selecting_all))
                        }
                        _ => Err(unsupported(name)),
                    }
                }),
            );
        }
        // Core.java:4584-4590. Keep the real mutable cursor flag scoped to
        // the live session; ISContextMenu saves and restores it.
        for name in ["isDisplayCursor", "setDisplayCursor"] {
            let old = get(&index, name)?;
            let weak = Rc::downgrade(&state);
            put(
                &index,
                name,
                function(name, move |thread, cf, n| {
                    let Some(state) = weak.upgrade().filter(|s| s.borrow().snapshot.is_some())
                    else {
                        let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                        let value = thread.call_args(&old, &args)?;
                        return if name == "setDisplayCursor" {
                            Ok(0)
                        } else {
                            cf.push(value)
                        };
                    };
                    if !super::exposer::is_instance(&cf.get(0), core_class) {
                        return Err(unsupported(name));
                    }
                    match (name, n) {
                        ("isDisplayCursor", 1) => cf.push(Object::Boolean(
                            state.borrow().display_cursor.unwrap_or(true),
                        )),
                        ("setDisplayCursor", 2) => {
                            state.borrow_mut().display_cursor = Some(boolean(&cf.get(1))?);
                            Ok(0)
                        }
                        _ => Err(unsupported(name)),
                    }
                }),
            );
        }
        for class in [
            &ITEM,
            &WORN_ITEMS,
            &WORN_ITEM,
            &CONTAINER,
            &PLAYER,
            &CELL,
            &SQUARE,
            &PARENT,
            &SCRIPT_ITEM,
            &BODY_DAMAGE,
            &BODY_PART,
            &MOODLES,
            &STATS,
            &FLUID_CONTAINER,
            &FLUID_PROPERTIES,
            &FLUID,
        ] {
            let key = manager.platform.class_object(class);
            // Kahlua caches class metatables by Java class name. Preserve
            // existing tables/methods (notably ScriptItem) for original
            // Java objects and the inactive script-loading phase.
            let meta = match Table::rawget(&metas, &key)? {
                Object::Table(meta) => meta,
                Object::Nil => manager.platform.new_table(),
                _ => return Err(unsupported("invalid class metatable")),
            };
            let previous = get(&meta, "__index")?;
            let weak = Rc::downgrade(&state);
            let statics = Rc::downgrade(&manager.statics);
            let index = function("inventory __index", move |thread, frame, _| {
                if proxy_kind(&frame.get(0)).is_none() {
                    let value = match &previous {
                        Object::Table(_) => thread.tableget(&previous, &frame.get(1))?,
                        Object::Function(_) | Object::Closure(_) => {
                            thread.call_args(&previous, &[frame.get(0), frame.get(1)])?
                        }
                        _ => Object::Nil,
                    };
                    return frame.push(value);
                }
                let method = str_obj(&frame.get(1))?;
                let weak = weak.clone();
                let statics = statics.clone();
                let label = method.clone();
                frame.push(function(&label, move |thread, cf, n| {
                    let state = weak
                        .upgrade()
                        .ok_or_else(|| unsupported("expired session"))?;
                    let kind =
                        proxy_kind(&cf.get(0)).ok_or_else(|| unsupported("invalid receiver"))?;
                    // InventoryItem.DoTooltip uses the original ISToolTipInv
                    // measure/render calls and the live item projection.
                    if method == "DoTooltip" {
                        let Kind::Item(id) = kind else {
                            return Err(unsupported("DoTooltip receiver"));
                        };
                        if n != 2 {
                            return Err(unsupported("DoTooltip arguments"));
                        }
                        let statics = statics
                            .upgrade()
                            .ok_or_else(|| unsupported("expired UI runtime"))?;
                        let item = state.borrow().item(id)?.clone();
                        super::ui_runtime::do_item_tooltip(&statics, &cf.get(1), &item)?;
                        return Ok(0);
                    }
                    let statics = statics
                        .upgrade()
                        .ok_or_else(|| unsupported("expired inventory runtime"))?;
                    let ret = dispatch(&state, &statics, thread, cf, n, kind, &method)?;
                    match ret {
                        Some(v) => cf.push(v),
                        None => Ok(0),
                    }
                }))
            });
            put(&meta, "__index", index);
            Table::rawset(&metas, key, Object::Table(meta));
        }
        for (name, kind) in [
            ("getSpecificPlayer", Kind::Player),
            ("getPlayer", Kind::Player),
            ("getCell", Kind::Cell),
        ] {
            let s = Rc::downgrade(&state);
            put(
                &manager.env,
                name,
                function(name, move |_, cf, n| {
                    if name == "getSpecificPlayer" && (n != 1 || num_obj(&cf.get(0))? != 0.0) {
                        return cf.push(Object::Nil);
                    }
                    let state = s.upgrade().ok_or_else(|| unsupported("expired session"))?;
                    if state.borrow().snapshot.is_none() {
                        return cf.push(Object::Nil);
                    }
                    let value = state.borrow().proxy(kind)?;
                    cf.push(value)
                }),
            );
        }
        // Original GetFloorContainer creates a temporary ItemContainer. Ground
        // is not supported: this one empty list exists only for the original
        // page's mandatory floor button. Reject non-floor construction.
        let floor_class = manager.platform.new_table();
        let s = Rc::downgrade(&state);
        put(
            &floor_class,
            "new",
            function("ItemContainer.new", move |_, cf, n| {
                if n != 3
                    || str_obj(&cf.get(0))? != "floor"
                    || !cf.get(1).is_nil()
                    || !cf.get(2).is_nil()
                {
                    return Err(unsupported("ItemContainer.new other than empty floor"));
                }
                let state = s.upgrade().ok_or_else(|| unsupported("expired session"))?;
                let value = state.borrow().proxy(Kind::Container(FLOOR))?;
                cf.push(value)
            }),
        );
        put(&manager.env, "ItemContainer", Object::Table(floor_class));
        // zombie.inventory.types.Key.setHighlightDoors:46-104. The static
        // HighlightDoor starts with a null key and an empty doors list. This
        // session admits only Normal/Literature items; the non-Key branch
        // therefore leaves that state empty. Never accept an actual Key or
        // foreign userdata, which would require the original world-door scan.
        let key_class = match get(&manager.env, "Key")? {
            Object::Table(table) => table,
            Object::Nil => manager.platform.new_table(),
            _ => return Err(unsupported("Key class table")),
        };
        let old_highlight = get(&key_class, "setHighlightDoors")?;
        let weak = Rc::downgrade(&state);
        put(
            &key_class,
            "setHighlightDoors",
            function("Key.setHighlightDoors", move |thread, cf, n| {
                let Some(state) = weak.upgrade().filter(|s| s.borrow().snapshot.is_some()) else {
                    if old_highlight.is_nil() {
                        return Err(unsupported(
                            "Key.setHighlightDoors outside inventory session",
                        ));
                    }
                    let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                    thread.call_args(&old_highlight, &args)?;
                    return Ok(0);
                };
                if n != 2 || num_obj(&cf.get(0))? != 0.0 {
                    return Err(unsupported(
                        "Key.setHighlightDoors nonlocal player or argument count",
                    ));
                }
                let item = cf.get(1);
                if !item.is_nil() {
                    let Object::Userdata(u) = &item else {
                        return Err(unsupported("Key.setHighlightDoors item"));
                    };
                    let p = u
                        .as_any()
                        .downcast_ref::<Proxy>()
                        .ok_or_else(|| unsupported("Key.setHighlightDoors foreign item"))?;
                    let Kind::Item(id) = p.kind else {
                        return Err(unsupported("Key.setHighlightDoors non-item"));
                    };
                    if !p.state.ptr_eq(&Rc::downgrade(&state)) {
                        return Err(unsupported("Key.setHighlightDoors foreign session"));
                    }
                    state.borrow().item(id)?;
                }
                Ok(0)
            }),
        );
        put(&manager.env, "Key", Object::Table(key_class));
        // ItemType.java:7-22; constants required by the real inventory Lua.
        // No arbitrary type registration or other scripting API is provided.
        if get(&manager.env, "ItemType")?.is_nil() {
            let types = manager.platform.new_table();
            for (name, id) in [
                ("ALARM_CLOCK", "alarmclock"),
                ("ALARM_CLOCK_CLOTHING", "alarmclockclothing"),
                ("ANIMAL", "animal"),
                ("CLOTHING", "clothing"),
                ("CONTAINER", "container"),
                ("DRAINABLE", "drainable"),
                ("FOOD", "food"),
                ("KEY", "key"),
                ("KEY_RING", "keyring"),
                ("LITERATURE", "literature"),
                ("MAP", "map"),
                ("MOVEABLE", "moveable"),
                ("NORMAL", "normal"),
                ("RADIO", "radio"),
                ("WEAPON", "weapon"),
                ("WEAPON_PART", "weaponpart"),
            ] {
                put(
                    &types,
                    name,
                    Object::Userdata(Rc::new(super::exposer::JavaObject {
                        class: &ITEM_TYPE,
                        id,
                    })),
                );
            }
            put(&manager.env, "ItemType", Object::Table(types));
        }
        let old_admin = get(&manager.env, "isAdmin")?;
        let weak = Rc::downgrade(&state);
        put(
            &manager.env,
            "isAdmin",
            function("isAdmin", move |thread, cf, n| {
                if n != 0 {
                    return Err(unsupported("isAdmin arguments"));
                }
                // GlobalObject.isAdmin: GameClient.client && role == Admin.
                if weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    cf.push(Object::Boolean(false))
                } else {
                    cf.push(thread.call_args(&old_admin, &[])?)
                }
            }),
        );
        install_body_part_type(manager, &state)?;
        let old_instanceof = get(&manager.env, "instanceof")?;
        let s = Rc::downgrade(&state);
        put(
            &manager.env,
            "instanceof",
            function("inventory instanceof", move |thread, cf, _| {
                let value = cf.get(0);
                let name = str_obj(&cf.get(1))?;
                let Some(kind) = proxy_kind(&value) else {
                    return cf.push(thread.call_args(&old_instanceof, &[value, cf.get(1)])?);
                };
                let state = s.upgrade().ok_or_else(|| unsupported("expired session"))?;
                let s = state.borrow();
                let yes = match kind {
                    Kind::Item(id) => {
                        name == "InventoryItem"
                            || if s.item(id)?.key_ring.is_some() {
                                name == "InventoryContainer"
                            } else if s.item(id)?.key_id.is_some() {
                                name == "Key"
                            } else if s.item(id)?.food.is_some() {
                                name == "Food"
                            } else if s.item(id)?.literature {
                                name == "Literature"
                            } else if s.item(id)?.wear_location.is_some() {
                                name == "Clothing"
                            } else if s.item(id)?.window_tool {
                                name == "HandWeapon"
                            } else if s.item(id)?.broken_glass.is_some() {
                                name == "Moveable"
                            } else {
                                name == "ComboItem"
                            }
                    }
                    Kind::Player => matches!(
                        name.as_str(),
                        "IsoPlayer" | "IsoGameCharacter" | "IsoMovingObject" | "IsoObject"
                    ),
                    _ => kind.class().name.rsplit('.').next() == Some(name.as_str()),
                };
                cf.push(Object::Boolean(yes))
            }),
        );
        let old_debug = get(&manager.env, "isDebugEnabled")?;
        let weak = Rc::downgrade(&state);
        let debug = manager.statics.debug;
        put(
            &manager.env,
            "isDebugEnabled",
            function("isDebugEnabled", move |thread, cf, n| {
                if n != 0 {
                    return Err(unsupported("isDebugEnabled arguments"));
                }
                if weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    cf.push(Object::Boolean(debug))
                } else {
                    cf.push(thread.call_args(&old_debug, &[])?)
                }
            }),
        );
        // LuaManager.GlobalObject.triggerEvent:5254-5290, LuaEventManager
        // checkEvent and main-thread dispatch. Reuse the actual registry,
        // including dynamically registered events and callbacks removed
        // during dispatch. Original script callback failures are protected;
        // this strict session reports them after all callbacks have run.
        let old_trigger = get(&manager.env, "triggerEvent")?;
        let weak = Rc::downgrade(&state);
        let statics = Rc::downgrade(&manager.statics);
        put(
            &manager.env,
            "triggerEvent",
            function("triggerEvent", move |thread, cf, n| {
                let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                if !weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    thread.call_args(&old_trigger, &args)?;
                    return Ok(0);
                }
                if !(1..=5).contains(&n) {
                    return Err(unsupported("triggerEvent argument count"));
                }
                let name = str_obj(&args[0])?;
                let statics = statics
                    .upgrade()
                    .ok_or_else(|| unsupported("expired event registry"))?;
                let env = statics.env()?;
                let results = statics
                    .events
                    .trigger_event(&name, &env, thread, &args[1..])?;
                let mut errors = Vec::new();
                for (closure, result) in results {
                    if !matches!(result.first(), Some(Object::Boolean(true))) {
                        errors.push(format!(
                            "{}: {}\n{}",
                            closure
                                .prototype
                                .file
                                .as_deref()
                                .unwrap_or("<Lua callback>"),
                            result
                                .get(1)
                                .map(Object::java_to_string)
                                .unwrap_or_default(),
                            result
                                .get(2)
                                .map(Object::java_to_string)
                                .unwrap_or_default()
                        ));
                    }
                }
                if !errors.is_empty() {
                    return Err(Throwable::runtime(format!(
                        "inventory event {name}: {}",
                        errors.join("\n")
                    )));
                }
                Ok(0)
            }),
        );
        // Modifier and select-all key state come from the host. No other
        // gameplay keybindings are forwarded. GameTime.isGamePaused
        // is false for normal-speed local play.
        for name in [
            "isShiftKeyDown",
            "isCtrlKeyDown",
            "isAltKeyDown",
            "isKeyDown",
            "isGamePaused",
        ] {
            let previous = get(&manager.env, name)?;
            let weak = Rc::downgrade(&state);
            put(
                &manager.env,
                name,
                function(name, move |thread, cf, n| {
                    let active = weak.upgrade().filter(|s| s.borrow().snapshot.is_some());
                    let Some(state) = active else {
                        let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                        return cf.push(thread.call_args(&previous, &args)?);
                    };
                    if n != if name == "isKeyDown" { 1 } else { 0 } {
                        return Err(unsupported(name));
                    }
                    let state = state.borrow();
                    let modifiers = state.modifiers;
                    cf.push(Object::Boolean(match name {
                        "isShiftKeyDown" => modifiers[0],
                        "isCtrlKeyDown" => modifiers[1],
                        "isAltKeyDown" => modifiers[2],
                        "isKeyDown" => match cf.get(0) {
                            // GameKeyboard LWJGL keycodes, LuaManager.java:7209-7230.
                            Object::Number(k) if k == 42.0 || k == 54.0 => modifiers[0],
                            Object::Number(k) if k == 29.0 || k == 157.0 => modifiers[1],
                            Object::Number(k) if k == 56.0 || k == 184.0 => modifiers[2],
                            Object::Number(30.0) => state.select_all_key,
                            _ => false,
                        },
                        _ => false,
                    }))
                }),
            );
        }
        // SpeedControls.java:24,117; this session does not expose speed
        // changes or the speed-control widget itself.
        let Object::Table(ui_manager) = get(&manager.env, "UIManager")? else {
            return Err(unsupported("UIManager table"));
        };
        let old_speed = get(&ui_manager, "getSpeedControls")?;
        let speed = manager.platform.new_table();
        put(
            &speed,
            "getCurrentGameSpeed",
            function("SpeedControls.getCurrentGameSpeed", |_, cf, n| {
                if n != 1 {
                    return Err(unsupported("SpeedControls.getCurrentGameSpeed arguments"));
                }
                cf.push(number(1))
            }),
        );
        put(
            &speed,
            "SetCurrentGameSpeed",
            function("SpeedControls.SetCurrentGameSpeed", |_, cf, n| {
                if n != 2 || num_obj(&cf.get(1))? != 1.0 {
                    return Err(unsupported("non-normal game speed"));
                }
                // This inventory session already runs at speed one.
                Ok(0)
            }),
        );
        let weak = Rc::downgrade(&state);
        put(
            &ui_manager,
            "getSpeedControls",
            function("UIManager.getSpeedControls", move |thread, cf, n| {
                if n != 0 {
                    return Err(unsupported("UIManager.getSpeedControls arguments"));
                }
                if weak
                    .upgrade()
                    .is_some_and(|s| s.borrow().snapshot.is_some())
                {
                    cf.push(Object::Table(speed.clone()))
                } else {
                    cf.push(thread.call_args(&old_speed, &[])?)
                }
            }),
        );
        // LuaManager.java:3884,3908-3933, IsoCamera single-player viewport.
        // The viewport is supplied by the host and changes with window resize.
        for name in [
            "getNumActivePlayers",
            "getPlayerScreenLeft",
            "getPlayerScreenTop",
            "getPlayerScreenWidth",
            "getPlayerScreenHeight",
        ] {
            let old = get(&manager.env, name)?;
            let state = Rc::downgrade(&state);
            let statics = Rc::downgrade(&manager.statics);
            put(
                &manager.env,
                name,
                function(name, move |thread, cf, n| {
                    if !state
                        .upgrade()
                        .is_some_and(|s| s.borrow().snapshot.is_some())
                    {
                        let args = (0..n).map(|i| cf.get(i)).collect::<Vec<_>>();
                        return cf.push(thread.call_args(&old, &args)?);
                    }
                    if name == "getNumActivePlayers" {
                        if n != 0 {
                            return Err(unsupported(name));
                        }
                        return cf.push(number(1));
                    }
                    if n != 1 || num_obj(&cf.get(0))? != 0.0 {
                        return Err(unsupported("nonlocal player viewport"));
                    }
                    let statics = statics
                        .upgrade()
                        .ok_or_else(|| unsupported("expired UI runtime"))?;
                    let [w, h] = statics
                        .state
                        .ui_runtime
                        .borrow()
                        .viewport
                        .ok_or_else(|| unsupported("missing UI viewport"))?;
                    cf.push(number(match name {
                        "getPlayerScreenWidth" => w,
                        "getPlayerScreenHeight" => h,
                        _ => 0,
                    }))
                }),
            );
        }
        Ok(Self { state })
    }

    pub fn set_snapshot(&self, snapshot: InventorySnapshot) -> Result<(), String> {
        let mut containers = HashSet::new();
        let mut handles = HashSet::new();
        let mut ids = HashSet::new();
        for i in &snapshot.items {
            if !handles.insert(i.handle)
                || !ids.insert(i.id)
                || !i.weight.is_finite()
                || !i.actual_weight.is_finite()
                || i.actual_weight < 0.0
                || !i.base_weight.is_finite()
                || i.base_weight < 0.0
                || i.literature != i.literature_data.is_some()
                || (i.literature && i.food.is_some())
                || i.mod_data_custom_name
                    .as_ref()
                    .is_some_and(|name| name != &i.name)
            {
                return Err("duplicate or invalid item snapshot".into());
            }
        }
        let mut owned = HashSet::new();
        for c in &snapshot.containers {
            if c.handle == FLOOR
                || !containers.insert(c.handle)
                || !c.weight.is_finite()
                || c.items
                    .iter()
                    .any(|i| !handles.contains(i) || !owned.insert(*i))
            {
                return Err("invalid container ownership snapshot".into());
            }
        }
        if !containers.contains(&snapshot.player) || owned != handles {
            return Err("incomplete inventory snapshot".into());
        }
        let mut accessible = HashSet::new();
        if snapshot
            .accessible
            .iter()
            .any(|id| *id == snapshot.player || !containers.contains(id) || !accessible.insert(*id))
        {
            return Err("invalid accessible inventory handles".into());
        }
        // Nested inventory containers have one containing item and cannot
        // point at the player root, share ownership, or form a cycle.
        let owners: HashMap<usize, usize> = snapshot
            .containers
            .iter()
            .flat_map(|c| c.items.iter().map(move |&i| (i, c.handle)))
            .collect();
        let mut parents = HashMap::new();
        for i in &snapshot.items {
            if let Some(inner) = i.key_ring {
                if inner == snapshot.player
                    || !containers.contains(&inner)
                    || parents.insert(inner, owners[&i.handle]).is_some()
                {
                    return Err("invalid nested inventory ownership".into());
                }
            }
        }
        for &inner in parents.keys() {
            let mut current = inner;
            let mut seen = HashSet::new();
            while let Some(&parent) = parents.get(&current) {
                if !seen.insert(current) {
                    return Err("cyclic nested inventory ownership".into());
                }
                current = parent;
            }
        }
        for i in &snapshot.items {
            add_proxy(&self.state, Kind::Item(i.handle));
            if i.fluid.is_some() {
                add_proxy(&self.state, Kind::FluidContainer(i.handle));
                add_proxy(&self.state, Kind::FluidProperties(i.handle));
            }
        }
        for k in [
            Kind::Stats,
            Kind::FluidWater,
            Kind::FluidCarbonatedWater,
            Kind::FluidBleach,
            Kind::FluidTaintedWater,
        ] {
            add_proxy(&self.state, k);
        }
        add_proxy(&self.state, Kind::BodyDamage);
        add_proxy(&self.state, Kind::Moodles);
        add_proxy(&self.state, Kind::WornItems);
        for (_, id) in &snapshot.context.worn {
            add_proxy(&self.state, Kind::WornItem(*id));
        }
        for index in 0..snapshot.context.body_parts.len() {
            add_proxy(&self.state, Kind::BodyPart(index));
        }
        for c in &snapshot.containers {
            add_proxy(&self.state, Kind::Container(c.handle));
            if c.handle != snapshot.player {
                add_proxy(&self.state, Kind::Parent(c.handle));
            }
        }
        let mut state = self.state.borrow_mut();
        if state.snapshot.as_ref() != Some(&snapshot) {
            // Consumed objects remain alive in the Rust arena, but their
            // inventory rows no longer exist. Drop cached visible rows before
            // Lua refreshContainer rebuilds itemslist and restores selection.
            state.removed_since_refresh |= state
                .snapshot
                .as_ref()
                .is_some_and(|old| old.items.iter().any(|i| !handles.contains(&i.handle)));
            if state.snapshot.as_ref().is_none_or(|old| {
                old.items != snapshot.items
                    || old.containers != snapshot.containers
                    || old.accessible != snapshot.accessible
                    || old.context.primary_hand != snapshot.context.primary_hand
                    || old.context.secondary_hand != snapshot.context.secondary_hand
                    || old.context.worn != snapshot.context.worn
            }) {
                state.dirty.extend(containers);
            }
            state.snapshot = Some(snapshot);
        }
        Ok(())
    }

    /// Real ISInventoryPage:new/initialise/addToUIManager, whose instantiate
    /// calls createChildren -> ISInventoryPane:new -> refreshBackpacks.
    /// The caller provides original placement rectangles; no widget imitation.
    pub fn boot(&self, manager: &mut LuaManager, rects: [InventoryRect; 2]) -> R<()> {
        if self.state.borrow().pages.is_some() {
            return Err(unsupported("boot twice"));
        }
        let class = get(&manager.env, "ISInventoryPage")?;
        if class.is_nil() {
            return Err(unsupported(
                "load original shared/client scripts before boot",
            ));
        }
        // LuaManager.RunLua deliberately logs and continues. Fail explicitly
        // for original inventory/UI dependencies, not unrelated game scripts.
        let logs = manager.loader.borrow();
        for entry in &logs.log {
            let relevant = [
                "ISInventoryPage.lua",
                "ISInventoryPane.lua",
                "ISInventoryItem.lua",
                "ISInventoryWindowContainerControls.lua",
                "ISLootWindowContainerControls.lua",
                "ISResizableButton.lua",
                "ISResizeWidget.lua",
                "ISScrollBar.lua",
                "ISButton.lua",
                "ISPanel.lua",
                "ISUIElement.lua",
                "ContainerButtonIcons.lua",
                "ISPlayerData.lua",
                "CCampfireSystem.lua",
            ]
            .iter()
            .any(|name| entry.contains(name));
            if relevant && !entry.starts_with("recursive require()") {
                return Err(Throwable::runtime(format!(
                    "inventory original script load: {entry}"
                )));
            }
        }
        drop(logs);
        // Singleplayer also loads the original server skill-book definitions.
        // Only this relevant file is needed; do not initialize server world.
        if get(&manager.env, "SkillBook")?.is_nil() {
            let filename = manager
                .loader
                .borrow()
                .get_absolute_path("media/lua/server/XpSystem/XPSystem_SkillBook.lua")
                .ok_or_else(|| unsupported("original XPSystem_SkillBook.lua missing"))?;
            super::lua_manager::run_lua(
                &manager.loader,
                &manager.platform,
                &manager.env,
                &mut manager.thread,
                &filename,
            )?;
            if get(&manager.env, "SkillBook")?.is_nil() {
                return Err(unsupported("original SkillBook definitions failed"));
            }
            if let Some(error) = manager
                .loader
                .borrow()
                .log
                .iter()
                .find(|entry| entry.contains("XPSystem_SkillBook.lua"))
            {
                return Err(Throwable::runtime(format!(
                    "inventory skill book script load: {error}"
                )));
            }
        }
        self.install_campfire_projection(manager)?;
        // ISEntityUI.ReadIni first creates an empty players table. This
        // isolated inventory session has no persisted entity-window layouts
        // or opened entity windows; no personal cache file is read/written.
        // Preserve original IsWindowOpen/EnsurePlayers and SetDragItem.
        if let Object::Table(entity_ui) = get(&manager.env, "ISEntityUI")? {
            if get(&entity_ui, "players")?.is_nil() {
                put(
                    &entity_ui,
                    "players",
                    Object::Table(manager.platform.new_table()),
                );
            }
        }
        let (root, floor) = {
            let s = self.state.borrow();
            (
                s.proxy(Kind::Container(s.snapshot()?.player))?,
                s.proxy(Kind::Container(FLOOR))?,
            )
        };
        let mut pages = [Object::Nil, Object::Nil];
        for (i, (rect, inventory)) in rects.into_iter().zip([root, floor]).enumerate() {
            let args = [
                number(rect.x),
                number(rect.y),
                number(rect.width),
                number(rect.height),
                inventory,
                Object::Boolean(i == 0),
                number(1.34),
            ];
            let page = invoke(&mut manager.thread, &class, "new", &args)?;
            manager
                .thread
                .table_set(&page, &Object::str("player"), &number(0))?;
            invoke(&mut manager.thread, &page, "initialise", &[])?;
            pages[i] = page;
        }
        let data = get(&manager.env, "ISPlayerData")?;
        if data.is_nil() {
            return Err(unsupported("ISPlayerData not loaded"));
        }
        // ISPlayerData.lua:3,87-108; original accessors read these fields.
        let pdata = manager.platform.new_table();
        put(&pdata, "playerInventory", pages[0].clone());
        manager
            .thread
            .table_set(&data, &number(1), &Object::Table(pdata.clone()))?;
        // Register one at a time, as the original createChildren performs an
        // initial refresh. The opposite pane does not yet exist at this point.
        for (index, page) in pages.iter().enumerate() {
            if index == 1 {
                put(&pdata, "lootInventory", page.clone());
            }
            invoke(&mut manager.thread, page, "addToUIManager", &[])?;
            invoke(&mut manager.thread, page, "setPinned", &[])?;
        }
        // ISPlayerDataObject.createInventoryInterface:60 passes the actual
        // Java UI elements, rather than the Lua page tables.
        let ui_manager = get(&manager.env, "UIManager")?;
        let register = manager
            .thread
            .tableget(&ui_manager, &Object::str("setPlayerInventory"))?;
        let player_element = manager
            .thread
            .tableget(&pages[0], &Object::str("javaObject"))?;
        let loot_element = manager
            .thread
            .tableget(&pages[1], &Object::str("javaObject"))?;
        manager
            .thread
            .call_args(&register, &[number(0), player_element, loot_element])?;
        super::ui_runtime::install_tooltip(manager)?;
        // ISPlayerDataObject.createInventoryInterface creates this original
        // context menu hidden. Pane.doButtons and updateTooltip read it.
        let context_class = get(&manager.env, "ISContextMenu")?;
        if context_class.is_nil() {
            return Err(unsupported("ISContextMenu not loaded"));
        }
        let context = invoke(
            &mut manager.thread,
            &context_class,
            "new",
            &[number(0), number(0), number(1), number(1)],
        )?;
        invoke(&mut manager.thread, &context, "initialise", &[])?;
        invoke(&mut manager.thread, &context, "addToUIManager", &[])?;
        invoke(
            &mut manager.thread,
            &context,
            "setVisible",
            &[Object::Boolean(false)],
        )?;
        manager
            .thread
            .table_set(&context, &Object::str("player"), &number(0))?;
        put(&pdata, "contextMenu", context);
        self.state.borrow_mut().pages = Some(pages);
        if get(&manager.env, "ComponentType")?.is_nil() {
            let types = manager.platform.new_table();
            // ComponentType.ContextMenuConfig, ordinal 19 (ID 23).
            put(
                &types,
                "ContextMenuConfig",
                Object::Userdata(Rc::new(super::exposer::JavaEnum {
                    class: &COMPONENT_TYPE,
                    name: "ContextMenuConfig",
                    ordinal: 19,
                })),
            );
            put(&manager.env, "ComponentType", Object::Table(types));
        }
        if get(&manager.env, "MoodleType")?.is_nil() {
            let types = manager.platform.new_table();
            put(
                &types,
                "FOOD_EATEN",
                Object::Userdata(Rc::new(super::exposer::JavaObject {
                    class: &MOODLE_TYPE,
                    id: "foodeaten",
                })),
            );
            put(&manager.env, "MoodleType", Object::Table(types));
        }
        for (global, class, entries) in [
            ("CharacterStat", &CHARACTER_STAT, &[("THIRST", 19)][..]),
            (
                "FluidCategory",
                &FLUID_CATEGORY,
                &[("Beverage", 0), ("Water", 11)][..],
            ),
            (
                "FluidType",
                &FLUID_TYPE,
                &[("Bleach", 10), ("Water", 0), ("CarbonatedWater", 16)][..],
            ),
        ] {
            let table = match get(&manager.env, global)? {
                Object::Table(t) => t,
                _ => manager.platform.new_table(),
            };
            for &(name, ordinal) in entries {
                if get(&table, name)?.is_nil() {
                    let constant = if global == "CharacterStat" {
                        Object::Userdata(Rc::new(super::exposer::JavaObject {
                            class,
                            id: "Thirst",
                        }))
                    } else {
                        Object::Userdata(Rc::new(super::exposer::JavaEnum {
                            class,
                            name,
                            ordinal,
                        }))
                    };
                    put(&table, name, constant);
                }
            }
            put(&manager.env, global, Object::Table(table));
        }
        let fluids = match get(&manager.env, "Fluid")? {
            Object::Table(t) => t,
            _ => manager.platform.new_table(),
        };
        for (name, kind) in [
            ("Water", Kind::FluidWater),
            ("CarbonatedWater", Kind::FluidCarbonatedWater),
            ("Bleach", Kind::FluidBleach),
            ("TaintedWater", Kind::FluidTaintedWater),
        ] {
            put(&fluids, name, self.state.borrow().proxy(kind)?);
        }
        put(&manager.env, "Fluid", Object::Table(fluids));
        install_evolved_recipe_query(manager, &self.state)?;
        timed::install(self, manager)?;
        context_menu::install(manager, &self.state)?;
        self.refresh(manager)
    }
    pub fn refresh(&self, manager: &mut LuaManager) -> R<()> {
        let pages = self
            .state
            .borrow()
            .pages
            .clone()
            .ok_or_else(|| unsupported("refresh before boot"))?;
        let removed = self.state.borrow().removed_since_refresh;
        if removed {
            for page in &pages {
                let pane = manager
                    .thread
                    .tableget(page, &Object::str("inventoryPane"))?;
                // renderdetails repopulates the transient visible row array.
                // Keep selected objects for the original save/restoreSelection.
                manager.thread.table_set(
                    &pane,
                    &Object::str("items"),
                    &Object::Table(manager.platform.new_table()),
                )?;
                manager
                    .thread
                    .table_set(&pane, &Object::str("mouseOverOption"), &number(0))?;
                let tooltip = manager.thread.tableget(&pane, &Object::str("toolRender"))?;
                if !tooltip.is_nil() {
                    invoke(&mut manager.thread, &tooltip, "removeFromUIManager", &[])?;
                    invoke(
                        &mut manager.thread,
                        &tooltip,
                        "setVisible",
                        &[Object::Boolean(false)],
                    )?;
                }
            }
        }
        for page in &pages {
            invoke(&mut manager.thread, page, "refreshBackpacks", &[])?;
        }
        self.state.borrow_mut().removed_since_refresh = false;
        Ok(())
    }
    /// The original CCampfireSystem methods remain in use. The projected
    /// global-object system contains no campfire objects (this session only
    /// exposes ordinary furniture); registration, mutation, and other world
    /// queries remain unsupported.
    fn install_campfire_projection(&self, manager: &mut LuaManager) -> R<()> {
        let class = get(&manager.env, "CCampfireSystem")?;
        let Object::Table(class_table) = &class else {
            return Err(unsupported("CCampfireSystem not loaded"));
        };
        if !get(class_table, "instance")?.is_nil() {
            return Ok(());
        }
        let instance = manager.platform.new_table();
        let system = manager.platform.new_table();
        let weak = Rc::downgrade(&self.state);
        put(
            &system,
            "getObjectAt",
            function("campfire projection getObjectAt", move |_, cf, n| {
                let state = weak
                    .upgrade()
                    .ok_or_else(|| unsupported("expired session"))?;
                let xyz = (
                    num_obj(&cf.get(1))? as i32,
                    num_obj(&cf.get(2))? as i32,
                    num_obj(&cf.get(3))? as i32,
                );
                if n != 4 || state.borrow().snapshot()?.square != Some(xyz) {
                    return Err(unsupported("campfire query outside projected square"));
                }
                cf.push(Object::Nil)
            }),
        );
        put(&instance, "system", Object::Table(system));
        put(&instance, "systemName", Object::str("campfire"));
        // CGlobalObjectSystem.new sets self.__index = self.
        put(class_table, "__index", class.clone());
        manager
            .thread
            .setmetatable(&Object::Table(instance.clone()), Some(class_table.clone()))?;
        put(class_table, "instance", Object::Table(instance));
        Ok(())
    }
    pub fn pages(&self) -> Option<[Object; 2]> {
        self.state.borrow().pages.clone()
    }
    pub fn display_cursor(&self) -> bool {
        self.state.borrow().display_cursor.unwrap_or(true)
    }
    /// Restore the original menu's visibility/cursor state after a failed
    /// context callback. An incomplete menu must not poison later frames.
    pub fn close_context_menu(&self, manager: &mut LuaManager) -> R<()> {
        let accessor = get(&manager.env, "getPlayerContextMenu")?;
        let context = manager.thread.call_args(&accessor, &[number(0)])?;
        if !context.is_nil() {
            invoke(&mut manager.thread, &context, "hideAndChildren", &[])?;
        }
        Ok(())
    }
    /// Use the installed ISContextMenu widget for the scoped adjacent-world actions.
    pub fn open_window_menu(
        &self,
        manager: &mut LuaManager,
        x: f64,
        y: f64,
        options: &[(&str, bool)],
    ) -> R<()> {
        self.state.borrow_mut().window_menu_selection = None;
        let class = get(&manager.env, "ISContextMenu")?;
        let getter = manager.thread.tableget(&class, &Object::str("get"))?;
        let menu = manager
            .thread
            .call_args(&getter, &[number(0), number(x), number(y)])?;
        for (index, (label, enabled)) in options.iter().enumerate() {
            let state = Rc::downgrade(&self.state);
            let callback = function("window context action", move |_, _, _| {
                if let Some(state) = state.upgrade() {
                    state.borrow_mut().window_menu_selection = Some(index);
                }
                Ok(0)
            });
            let option = invoke(
                &mut manager.thread,
                &menu,
                "addOption",
                &[Object::str(label), Object::Nil, callback],
            )?;
            if let Object::Table(t) = option {
                put(&t, "notAvailable", Object::Boolean(!enabled));
            }
        }
        Ok(())
    }
    pub fn take_window_menu_selection(&self) -> Option<usize> {
        self.state.borrow_mut().window_menu_selection.take()
    }
    pub fn window_menu_visible(&self, manager: &mut LuaManager) -> R<bool> {
        let accessor = get(&manager.env, "getPlayerContextMenu")?;
        let context = manager.thread.call_args(&accessor, &[number(0)])?;
        if context.is_nil() {
            return Ok(false);
        }
        boolean(&invoke(&mut manager.thread, &context, "getIsVisible", &[])?)
    }
    pub fn set_inventory_pages_visible(&self, manager: &mut LuaManager, visible: bool) -> R<()> {
        if let Some(pages) = self.pages() {
            for page in pages {
                invoke(
                    &mut manager.thread,
                    &page,
                    "setVisible",
                    &[Object::Boolean(visible)],
                )?;
            }
        }
        Ok(())
    }
    /// Current projected IsoObject highlight state, keyed by furniture container.
    pub fn container_highlights(&self) -> HashMap<usize, ContainerHighlight> {
        self.state.borrow().highlights.clone()
    }
    pub fn select_container(&self, manager: &mut LuaManager, handle: usize) -> R<()> {
        let pages = self
            .pages()
            .ok_or_else(|| unsupported("select before boot"))?;
        let (container, on_character) = {
            let state = self.state.borrow();
            let snap = state.snapshot()?;
            if snap.floor == Some(handle) || handle == FLOOR {
                (state.proxy(Kind::Container(FLOOR))?, false)
            } else {
                state.container(handle)?;
                if !snap.accessible.contains(&handle) {
                    return Err(unsupported("inaccessible loot container"));
                }
                (
                    state.proxy(Kind::Container(handle))?,
                    state.outermost_container(handle)? == snap.player,
                )
            }
        };
        invoke(
            &mut manager.thread,
            &pages[usize::from(!on_character)],
            "selectButtonForContainer",
            &[container],
        )?;
        Ok(())
    }
    pub fn resize(&self, manager: &mut LuaManager, rects: [InventoryRect; 2]) -> R<()> {
        let pages = self
            .pages()
            .ok_or_else(|| unsupported("resize before boot"))?;
        for (page, rect) in pages.iter().zip(rects) {
            for (method, value) in [
                ("setX", rect.x),
                ("setY", rect.y),
                ("setWidth", rect.width),
                ("setHeight", rect.height),
            ] {
                invoke(&mut manager.thread, page, method, &[number(value)])?;
            }
        }
        Ok(())
    }
    pub fn take_transfer_requests(&self) -> Vec<TransferRequest> {
        std::mem::take(&mut self.state.borrow_mut().requests)
    }
    /// Contextual equipment uses the same installed constructor and queue
    /// as the inventory menu, with an exact already-owned root item.
    pub fn queue_context_equip(
        &self,
        manager: &mut LuaManager,
        item: usize,
        primary: bool,
    ) -> R<()> {
        let (character, item) = {
            let state = self.state.borrow();
            if state.timed.current.is_some()
                || state.owner(item)? != state.snapshot()?.player
                || !state.item(item)?.hand_equip_eligible
            {
                return Err(unsupported(
                    "context equip requires an idle queue and admitted root item",
                ));
            }
            (state.proxy(Kind::Player)?, state.proxy(Kind::Item(item))?)
        };
        let class = get(&manager.env, "ISEquipWeaponAction")?;
        let action = invoke(
            &mut manager.thread,
            &class,
            "new",
            &[
                character,
                item,
                number(50),
                Object::Boolean(primary),
                Object::Boolean(false),
                Object::Boolean(false),
            ],
        )?;
        let queue = get(&manager.env, "ISTimedActionQueue")?;
        let add = manager.thread.tableget(&queue, &Object::str("add"))?;
        manager.thread.call_args(&add, &[action])?;
        Ok(())
    }
    /// Original single-player transfer queue for a player-owned nested item.
    pub fn queue_context_transfer(
        &self,
        manager: &mut LuaManager,
        item: usize,
        source: usize,
    ) -> R<()> {
        let (character, item, src, dest) = {
            let state = self.state.borrow();
            let root = state.snapshot()?.player;
            if state.timed.current.is_some()
                || state.owner(item)? != source
                || source == root
                || state.outermost_container(source)? != root
            {
                return Err(unsupported(
                    "context transfer requires an owned nested item and idle queue",
                ));
            }
            (
                state.proxy(Kind::Player)?,
                state.proxy(Kind::Item(item))?,
                state.proxy(Kind::Container(source))?,
                state.proxy(Kind::Container(root))?,
            )
        };
        let class = get(&manager.env, "ISInventoryTransferAction")?;
        let action = invoke(
            &mut manager.thread,
            &class,
            "new",
            &[character, item, src, dest, number(0)],
        )?;
        let queue = get(&manager.env, "ISTimedActionQueue")?;
        let add = manager.thread.tableget(&queue, &Object::str("add"))?;
        manager.thread.call_args(&add, &[action])?;
        Ok(())
    }
    pub fn cancel_context_transfer(
        &self,
        manager: &mut LuaManager,
        item: usize,
        source: usize,
    ) -> R<()> {
        timed::cancel_transfer(self, manager, item, source)
    }
    pub fn cancel_context_equip(&self, manager: &mut LuaManager) -> R<()> {
        timed::cancel_equipment(self, manager)
    }
    /// Advance the original queue's scoped ordinary Take All action at the
    /// host's simulation tick. Each transfer is committed to the live arena
    /// and the snapshot is refreshed before validating the next item.
    pub fn tick_timed_actions(
        &self,
        manager: &mut LuaManager,
        multiplier: f32,
        moving: bool,
        running: bool,
        apply: impl FnMut(TimedInventoryRequest) -> Result<InventorySnapshot, String>,
    ) -> Result<(), String> {
        timed::tick(self, manager, multiplier, moving, running, apply)
    }
    /// Live stat read for original thirst-sensitive context options, without
    /// invalidating the inventory layout on each needs tick.
    pub fn set_thirst(&self, thirst: f32) {
        if let Some(snapshot) = &mut self.state.borrow_mut().snapshot {
            snapshot.context.thirst = thirst;
        }
    }
    pub fn set_aiming(&self, aiming: bool) {
        if let Some(snapshot) = &mut self.state.borrow_mut().snapshot {
            snapshot.context.aiming = aiming;
        }
    }
    pub fn take_nullify_aiming(&self) -> bool {
        std::mem::take(&mut self.state.borrow_mut().nullify_aiming_requested)
    }
    pub fn equipment_animation(&self) -> Option<(&'static str, &'static str)> {
        let s = self.state.borrow();
        let a = s.timed.current.as_ref()?;
        let mode = a.equipment?;
        let item = s
            .snapshot
            .as_ref()?
            .items
            .iter()
            .find(|i| i.handle == a.item)?;
        let loc = item
            .wear_location
            .as_deref()
            .unwrap_or("")
            .trim_start_matches("base:");
        let location = match loc {
            "eyes" | "nose" | "hat" | "fullhat" => "Face",
            "pants" | "pantsskinny" | "shortpants" => "Legs",
            "shoes" | "socks" => "Feet",
            "jacket" | "shirt" | "shortsleeveshirt" => "Jacket",
            "tshirt" | "sweater" => "Pullover",
            _ => "",
        };
        match mode {
            EquipmentAction::Wear => Some(("WearClothing", location)),
            EquipmentAction::Unequip if item.wear_location.is_some() => {
                Some(("WearClothing", location))
            }
            EquipmentAction::Unequip => Some(("UnequipItem", "")),
            _ => Some(("EquipItem", "")),
        }
    }
    pub fn timed_action_active(&self) -> bool {
        self.state.borrow().timed.current.is_some()
    }
    /// Host keyboard modifier state for the next original mouse callback.
    pub fn set_modifiers(&self, shift: bool, ctrl: bool, alt: bool) {
        self.state.borrow_mut().modifiers = [shift, ctrl, alt];
    }
    /// Host physical A-key state for ISInventoryPane:update's Ctrl+A check.
    /// The Lua script checks Ctrl and selection eligibility independently.
    pub fn set_select_all_key(&self, pressed: bool) {
        self.state.borrow_mut().select_all_key = pressed;
    }
    /// ISInventoryPane.selectIndex and ISInventoryPage.ensureVisible on the rendered Lua rows.
    pub fn navigate_row(
        &self,
        manager: &mut LuaManager,
        loot: bool,
        current: i32,
        delta: i32,
    ) -> R<i32> {
        let pages = self
            .pages()
            .ok_or_else(|| unsupported("navigation before boot"))?;
        let page = &pages[usize::from(loot)];
        let t = &mut manager.thread;
        let pane = t.tableget(page, &Object::str("inventoryPane"))?;
        let Object::Table(items) = t.tableget(&pane, &Object::str("items"))? else {
            return Ok(0);
        };
        let count = Table::len(&items)?;
        if count == 0 {
            return Ok(0);
        }
        let row = if current == 0 && delta < 0 {
            count
        } else {
            (current + delta - 1).rem_euclid(count) + 1
        };
        t.table_set(
            &pane,
            &Object::str("selected"),
            &Object::Table(manager.platform.new_table()),
        )?;
        invoke(t, &pane, "selectIndex", &[number(row)])?;
        invoke(t, page, "ensureVisible", &[number(row)])?;
        let selected = t.tableget(&pane, &Object::str("selected"))?;
        if t.tableget(&selected, &number(row))?.is_nil() {
            return Err(unsupported("row selection failed"));
        }
        Ok(row)
    }

    /// Explicit bridge for the host's transfer key. Read the real pane's
    /// selected group(s) with ISInventoryPane.getActualItems, not a Rust row
    /// index. Caller still validates capacity, reach and applies runtime move.
    /// Does not claim to implement ISTimedActionQueue or ground transfers.
    pub fn request_selected(&self, manager: &mut LuaManager, from_player: bool) -> R<()> {
        let pages = self
            .pages()
            .ok_or_else(|| unsupported("selection before boot"))?;
        let from = usize::from(!from_player);
        let pane = manager
            .thread
            .tableget(&pages[from], &Object::str("inventoryPane"))?;
        let target_pane = manager
            .thread
            .tableget(&pages[1 - from], &Object::str("inventoryPane"))?;
        let source = manager.thread.tableget(&pane, &Object::str("inventory"))?;
        let dest = manager
            .thread
            .tableget(&target_pane, &Object::str("inventory"))?;
        let (Some(Kind::Container(source)), Some(Kind::Container(destination))) =
            (proxy_kind(&source), proxy_kind(&dest))
        else {
            return Err(unsupported("selection container"));
        };
        let floor_id = self.state.borrow().snapshot()?.floor;
        let source = if source == FLOOR {
            floor_id.ok_or_else(|| unsupported("ground or same-container transfer"))?
        } else {
            source
        };
        let destination = if destination == FLOOR {
            floor_id.ok_or_else(|| unsupported("ground or same-container transfer"))?
        } else {
            destination
        };
        if source == destination {
            return Err(unsupported("ground or same-container transfer"));
        }
        let selected = manager.thread.tableget(&pane, &Object::str("selected"))?;
        let Object::Table(selected) = selected else {
            return Err(unsupported("selection table"));
        };
        let dense = manager.platform.new_table();
        let mut keys = selected.borrow().keys();
        keys.sort_by(|a, b| match (a, b) {
            (Object::Number(a), Object::Number(b)) => a.total_cmp(b),
            _ => std::cmp::Ordering::Equal,
        });
        for (index, key) in keys.iter().enumerate() {
            Table::rawset_int(&dense, index as i32 + 1, Table::rawget(&selected, key)?);
        }
        let class = get(&manager.env, "ISInventoryPane")?;
        let actual = manager
            .thread
            .tableget(&class, &Object::str("getActualItems"))?;
        let items = manager.thread.call_args(&actual, &[Object::Table(dense)])?;
        let Object::Table(items) = items else {
            return Err(unsupported("selection list"));
        };
        let mut state = self.state.borrow_mut();
        let snapshot = state.snapshot()?;
        if [source, destination]
            .iter()
            .any(|id| *id != snapshot.player && !snapshot.accessible.contains(id))
        {
            return Err(unsupported("inaccessible transfer container"));
        }
        let mut i = 1;
        let mut requests = Vec::new();
        let mut seen = HashSet::new();
        loop {
            let value = Table::rawget_int(&items, i)?;
            if value.is_nil() {
                break;
            }
            let Some(Kind::Item(item)) = proxy_kind(&value) else {
                return Err(unsupported("selected non-item"));
            };
            if state.owner(item)? != source {
                return Err(unsupported("stale selection"));
            }
            if seen.insert(item) {
                requests.push(TransferRequest {
                    item,
                    source,
                    destination,
                });
            }
            i += 1;
        }
        state.requests.extend(requests);
        Ok(())
    }
}

/// InventoryItem.getName delegates to FluidContainer.getUiName.
pub(super) fn fluid_item_name(
    statics: &super::exposer::JavaStatics,
    item: &InventoryItem,
) -> R<String> {
    use crate::java_formatter::FormatArg;
    let f = item
        .fluid
        .as_ref()
        .ok_or_else(|| unsupported("missing fluid name"))?;
    let client = statics
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| unsupported("fluid translator"))?;
    let mut tr = client.translator.borrow_mut();
    let container = tr.get_fluid_text(&format!("Fluid_Container_{}", f.container_name));
    if let Some(kind) = f.fluid_type.as_ref().filter(|_| f.amount != 0.0) {
        let fluid = tr.get_fluid_text(&format!("Fluid_Name_{kind}"));
        tr.get_text(
            "Fluid_HoldingOneType",
            &[FormatArg::Str(container), FormatArg::Str(fluid)],
        )
        .map_err(Throwable::runtime)
    } else if item
        .tags
        .iter()
        .any(|tag| matches!(tag.as_str(), "base:omitemptyfromname" | "omitemptyfromname"))
    {
        Ok(container)
    } else {
        tr.get_text("Fluid_HoldingNone", &[FormatArg::Str(container)])
            .map_err(Throwable::runtime)
    }
}

fn dispatch(
    state: &Rc<RefCell<State>>,
    statics: &Rc<super::exposer::JavaStatics>,
    thread: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    kind: Kind,
    method: &str,
) -> R<Option<Object>> {
    let s = state.borrow();
    let snapshot = s.snapshot()?;
    let equipped = |id: usize| {
        snapshot.context.primary_hand == Some(id)
            || snapshot.context.secondary_hand == Some(id)
            || snapshot.context.worn.iter().any(|(_, i)| *i == id)
    };
    let hand = |id: Option<usize>| {
        id.map(|i| s.proxy(Kind::Item(i)))
            .transpose()
            .map(|o| o.unwrap_or(Object::Nil))
    };
    let mut body_location = |name: &str| -> R<Object> {
        // Use the original registered singleton, not a newly allocated key.
        let env = thread.get_environment();
        let table = get(&env, "ItemBodyLocation")?;
        let name = name
            .trim_start_matches("base:")
            .to_ascii_lowercase()
            .replace('_', "");
        let key = match name.as_str() {
            "tshirt" => "TSHIRT",
            "shirt" => "SHIRT",
            "shortsleeveshirt" => "SHORT_SLEEVE_SHIRT",
            "pants" => "PANTS",
            "pantsskinny" => "PANTS_SKINNY",
            "shortpants" => "SHORT_PANTS",
            "shoes" => "SHOES",
            "socks" => "SOCKS",
            "eyes" => "EYES",
            "nose" => "NOSE",
            "hands" => "HANDS",
            "hat" => "HAT",
            "fullhat" => "FULL_HAT",
            "jacket" => "JACKET",
            "sweater" => "SWEATER",
            "underwear" => "UNDERWEAR",
            "underwearbottom" => "UNDERWEAR_BOTTOM",
            "underweartop" => "UNDERWEAR_TOP",
            _ => return Err(unsupported(&format!("wear location {name}"))),
        };
        let result = thread.tableget(&table, &Object::str(key))?;
        if result.is_nil() {
            return Err(unsupported("body location singleton"));
        }
        Ok(result)
    };
    let value = match kind {
        Kind::WornItems => match method {
            "size" => number(snapshot.context.worn.len() as i32),
            "get" => {
                let index = num_obj(&cf.get(1))? as usize;
                let (_, id) = snapshot
                    .context
                    .worn
                    .get(index)
                    .ok_or_else(|| unsupported("worn index"))?;
                s.proxy(Kind::WornItem(*id))?
            }
            "contains" => Object::Boolean(
                matches!(proxy_kind(&cf.get(1)),Some(Kind::Item(id)) if snapshot.context.worn.iter().any(|(_,i)|*i==id)),
            ),
            _ => return Err(unsupported(method)),
        },
        Kind::WornItem(id) => match method {
            "getItem" => s.proxy(Kind::Item(id))?,
            "getLocation" => body_location(
                &snapshot
                    .context
                    .worn
                    .iter()
                    .find(|(_, i)| *i == id)
                    .ok_or_else(|| unsupported("stale worn item"))?
                    .0,
            )?,
            _ => return Err(unsupported(method)),
        },
        Kind::Item(id) => {
            if s.item(id).is_err()
                && s.proxies.contains_key(&Kind::Item(id))
                && matches!(method, "getWorldItem" | "getContainer")
            {
                return Ok(Some(Object::Nil));
            }
            let i = s.item(id)?;
            match method {
                "getScriptItem" => {
                    let client = statics
                        .state
                        .client
                        .borrow()
                        .clone()
                        .ok_or_else(|| unsupported("script client unavailable"))?;
                    let shared = client
                        .shared
                        .get()
                        .ok_or_else(|| unsupported("item scripts unavailable"))?;
                    let index = *shared
                        .item_by_full_type
                        .get(&i.full_type)
                        .ok_or_else(|| unsupported("item script missing"))?;
                    drop(s);
                    add_proxy(state, Kind::ScriptItem(index));
                    return Ok(Some(state.borrow().proxy(Kind::ScriptItem(index))?));
                }
                "getClothingItemExtra"
                | "getClothingItemExtraOption"
                | "isCanBandage"
                | "getMakeUpType"
                | "isTrap"
                | "isRemoteController"
                | "isTwoHandWeapon"
                | "isRequiresEquippedBothHands"
                | "getWorldStaticItem"
                | "hasComponent" => {
                    let client = statics
                        .state
                        .client
                        .borrow()
                        .clone()
                        .ok_or_else(|| unsupported("script client unavailable"))?;
                    let shared = client
                        .shared
                        .get()
                        .ok_or_else(|| unsupported("item scripts unavailable"))?;
                    let index = *shared
                        .item_by_full_type
                        .get(&i.full_type)
                        .ok_or_else(|| unsupported("item script missing"))?;
                    context_item(&shared.scripts.items[index], i, method, &cf.get(1))?
                }
                "getMaxAmmo" => number(i.context.max_ammo),
                "getCurrentUsesFloat" => number(i.context.current_uses_float),
                "getReplaceOnUse" => option_text(&i.context.replace_on_use),
                "canBeActivated" => Object::Boolean(i.context.can_be_activated),
                "canBeWrite" if i.literature => Object::Boolean(i.context.can_be_write),
                // Admitted Normal/Literature only, with no media, animal
                // track or fluid component state (host importer rejects it).
                "getMediaData" | "getAnimalTracks" => Object::Nil,
                "IsMap" => Object::Boolean(false),
                "isWaterSource" | "isWaterOnlySource" => {
                    Object::Boolean(i.fluid.as_ref().is_some_and(|f| {
                        f.amount != 0.0
                            && matches!(f.fluid_type.as_deref(), Some("Water" | "CarbonatedWater"))
                    }))
                }
                "isSealed" => {
                    Object::Boolean(i.fluid.as_ref().is_some_and(|f| !f.can_player_empty))
                }
                "IsDrainable" | "isDrainable" => Object::Boolean(false),
                "getEatType" | "getOpeningRecipe" | "getCustomMenuOption" if i.fluid.is_some() => {
                    let f = i.fluid.as_ref().unwrap();
                    match method {
                        "getEatType" => option_text(&f.eat_type),
                        "getOpeningRecipe" => option_text(&f.opening_recipe),
                        _ => {
                            let key = f
                                .custom_context_menu
                                .as_ref()
                                .map(|k| format!("ContextMenu_{k}"));
                            drop(s);
                            if let Some(key) = key {
                                let env = thread.get_environment();
                                return thread
                                    .call_args(&get(&env, "getText")?, &[Object::str(&key)])
                                    .map(Some);
                            }
                            return Ok(Some(Object::Nil));
                        }
                    }
                }
                "getTextureFluidMask" | "getTextureColorMask" if i.fluid.is_some() => {
                    let f = i.fluid.as_ref().unwrap();
                    let texture = if method == "getTextureFluidMask" {
                        f.fluid_mask.clone()
                    } else {
                        f.color_mask.clone()
                    };
                    drop(s);
                    if let Some(texture) = texture {
                        let env = thread.get_environment();
                        return thread
                            .call_args(&get(&env, "getTexture")?, &[Object::str(&texture)])
                            .map(Some);
                    }
                    return Ok(Some(Object::Nil));
                }
                "getName" if i.fluid.is_some() => Object::str(&fluid_item_name(statics, i)?),
                "getName" | "getDisplayName" => Object::str(&i.name),
                "getFullType" => Object::str(&i.full_type),
                "getType" => Object::str(
                    i.full_type
                        .split_once('.')
                        .map_or(i.full_type.as_str(), |(_, n)| n),
                ),
                "getID" => number(i.id),
                "getKeyId" if i.key_id.is_some() => number(i.key_id.unwrap()),
                "isPadlock" if i.key_id.is_some() => Object::Boolean(i.key_is_padlock),
                "isDigitalPadlock" if i.key_id.is_some() => {
                    Object::Boolean(i.key_is_digital_padlock)
                }
                "getInventory" if i.key_ring.is_some() => {
                    s.proxy(Kind::Container(i.key_ring.unwrap()))?
                }
                "getVisual" if i.key_ring.is_some() => Object::Nil,
                "getCategory" => Object::str(&i.category),
                "getDisplayCategory" => option_text(&i.display_category),
                "getUnequippedWeight" => number(i.weight),
                "getWeight" => number(i.base_weight),
                "getActualWeight" => number(i.actual_weight),
                "isHumanCorpse" => Object::Boolean(timed::human_corpse(i)),
                "isForceDropHeavyItem" => Object::Boolean(timed::heavy_item(i)),
                // No crafting or consumed items in the admitted arena.
                "getIsCraftingConsumed" => Object::Boolean(false),
                "getCondition" => number(i.condition),
                "getConditionMax" => number(i.condition_max),
                "CanBeDroppedOnFloor" if i.broken_glass.is_some() => Object::Boolean(false),
                "getSpriteGrid" if i.broken_glass.is_some() => Object::Nil,
                "getWorldSprite" if i.broken_glass.is_some() => {
                    Object::str(&format!("brokenglass_1_{}", i.broken_glass.unwrap()))
                }
                "hasHeadCondition" => Object::Boolean(i.tool_head.is_some()),
                "getHeadCondition" => number(i.tool_head.map_or(0, |h| h.0)),
                "getHeadConditionMax" => number(i.tool_head.map_or(0, |h| h.1)),
                "isFavorite" => Object::Boolean(i.favorite),
                "isHidden" => Object::Boolean(i.hidden),
                "isBroken" => Object::Boolean(i.condition <= 0),
                "IsLiterature" => Object::Boolean(i.literature),
                "hasModData" => Object::Boolean(i.mod_data_custom_name.is_some()),
                "getModData" => {
                    let table = thread.platform.new_table();
                    if let Some(name) = &i.mod_data_custom_name {
                        put(&table, "customName", Object::str(name));
                    }
                    Object::Table(table)
                }
                "getSkillTrained"
                | "getLvlSkillTrained"
                | "getNumLevelsTrained"
                | "getMaxLevelTrained"
                | "getNumberOfPages"
                | "getLearnedRecipes" => {
                    let l = i
                        .literature_data
                        .as_ref()
                        .ok_or_else(|| unsupported("Literature method on ordinary item"))?;
                    match method {
                        "getSkillTrained" => Object::str(&l.skill_trained),
                        "getLvlSkillTrained" => number(l.lvl_skill_trained),
                        "getNumLevelsTrained" => number(l.num_levels_trained),
                        // Literature.java:440-442.
                        "getMaxLevelTrained" => {
                            number(l.lvl_skill_trained + l.num_levels_trained - 1)
                        }
                        "getNumberOfPages" => number(l.number_of_pages),
                        "getLearnedRecipes" => l
                            .learned_recipes
                            .as_ref()
                            .map(|recipes| list(recipes.iter().map(|r| Object::str(r)).collect()))
                            .unwrap_or(Object::Nil),
                        _ => unreachable!(),
                    }
                }
                "IsFood" | "isFood" => Object::Boolean(i.food.is_some()),
                "isItemType" => {
                    let name = registry_id(&cf.get(1))?;
                    Object::Boolean(if i.key_id.is_some() {
                        name.ends_with("key")
                    } else if i.key_ring.is_some() {
                        name.ends_with("container")
                    } else if i.food.is_some() {
                        name.ends_with("food")
                    } else if i.literature {
                        name.ends_with("literature")
                    } else if i.window_tool {
                        name.ends_with("weapon")
                    } else if i.broken_glass.is_some() {
                        name.ends_with("moveable")
                    } else if i.wear_location.is_some() {
                        name.ends_with("clothing")
                    } else {
                        name.ends_with("normal")
                    })
                }
                "getModule" => Object::str(i.full_type.split_once('.').map_or("Base", |(m, _)| m)),
                "getBaseHunger"
                | "getHungChange"
                | "getHungerChange"
                | "getThirstChange"
                | "getUnhappyChange"
                | "getBoredomChange"
                | "getEnduranceChange"
                | "getStressChange"
                | "getFatigueChange"
                | "getHeat"
                | "getAge"
                | "getCookingTime"
                | "getMinutesToCook"
                | "getMinutesToBurn"
                | "isFrozen"
                | "isTainted"
                | "isCooked"
                | "isBurnt"
                | "isIsCookable"
                | "isRotten"
                | "isFresh"
                | "isbDangerousUncooked"
                | "isGoodHot"
                | "isBadCold"
                | "getEatType"
                | "getEatTime"
                | "getCustomEatSound"
                | "getCustomMenuOption"
                | "getOpeningRecipe"
                | "getRequireInHandOrInventory"
                | "getHerbalistType"
                | "getCalories"
                | "getCarbohydrates"
                | "getProteins"
                | "getLipids"
                | "haveExtraItems"
                | "getExtraItems"
                    if i.food.is_some() =>
                {
                    let f = i.food.as_ref().unwrap();
                    match method {
                        "getBaseHunger" => number(f.base_hunger),
                        "getHungChange" => number(f.hung_change),
                        "getHungerChange" => number(f.hunger_change),
                        "getThirstChange" => number(f.thirst_change),
                        "getUnhappyChange" => number(f.unhappy_change),
                        "getBoredomChange" => number(f.boredom_change),
                        "getEnduranceChange" => number(f.endurance_change),
                        "getStressChange" => number(f.stress_change),
                        "getFatigueChange" => number(f.fatigue_change),
                        "getHeat" => number(f.heat),
                        "getAge" => number(f.age),
                        "getCookingTime" => number(f.cooking_time),
                        "getMinutesToCook" => number(f.minutes_to_cook),
                        "getMinutesToBurn" => number(f.minutes_to_burn),
                        "isFrozen" => Object::Boolean(f.frozen),
                        "isTainted" => Object::Boolean(f.tainted),
                        "isCooked" => Object::Boolean(f.cooked),
                        "isBurnt" => Object::Boolean(f.burnt),
                        "isIsCookable" => Object::Boolean(f.cookable),
                        "isRotten" => Object::Boolean(f.rotten),
                        "isFresh" => Object::Boolean(f.fresh),
                        "isbDangerousUncooked" => Object::Boolean(f.dangerous_uncooked),
                        "isGoodHot" => Object::Boolean(f.good_hot),
                        "isBadCold" => Object::Boolean(f.bad_cold),
                        "getEatType" => option_text(&f.eat_type),
                        "getEatTime" => number(f.eat_time),
                        "getCustomEatSound" => option_text(&f.custom_eat_sound),
                        "getOpeningRecipe" => option_text(&f.opening_recipe),
                        "getHerbalistType" => option_text(&f.herbalist_type),
                        "getCustomMenuOption" => {
                            let key = f
                                .custom_context_menu
                                .as_ref()
                                .map(|k| format!("ContextMenu_{k}"));
                            drop(s);
                            if let Some(key) = key {
                                let env = thread.get_environment();
                                return thread
                                    .call_args(&get(&env, "getText")?, &[Object::str(&key)])
                                    .map(Some);
                            }
                            return Ok(Some(Object::Nil));
                        }
                        "getRequireInHandOrInventory" => f
                            .require_in_hand_or_inventory
                            .as_ref()
                            .map(|v| list(v.iter().map(|s| Object::str(s)).collect()))
                            .unwrap_or(Object::Nil),
                        "getCalories" => number(f.calories),
                        "getCarbohydrates" => number(f.carbohydrates),
                        "getProteins" => number(f.proteins),
                        "getLipids" => number(f.lipids),
                        "haveExtraItems" => {
                            if !f.ordinary {
                                return Err(unsupported("food extra items outside admitted scope"));
                            }
                            Object::Boolean(false)
                        }
                        "getExtraItems" => {
                            if !f.ordinary {
                                return Err(unsupported("food extra items outside admitted scope"));
                            }
                            Object::Nil
                        }
                        _ => unreachable!(),
                    }
                }
                "hasTag" => {
                    let name = registry_id(&cf.get(1))?;
                    Object::Boolean(i.tags.iter().any(|tag| {
                        tag == &name || tag.strip_prefix("base:") == Some(name.as_str())
                    }))
                }
                "getContainer" => {
                    let o = s.owner(id)?;
                    let cid = if snapshot.floor == Some(o) { FLOOR } else { o };
                    s.proxy(Kind::Container(cid))?
                }
                "getTex" | "getTexture" | "getIcon" => {
                    let icon = i.icon.clone();
                    drop(s);
                    if let Some(icon) = icon {
                        let env = thread.get_environment();
                        let f = get(&env, "getTexture")?;
                        return thread.call_args(&f, &[Object::str(&icon)]).map(Some);
                    }
                    return Ok(Some(Object::Nil));
                }
                // Java InventoryItem.updateAge is empty. The live host owns
                // age of the admitted shelf-stable Food; no UI-side aging.
                "updateAge" if i.food.as_ref().is_none_or(|f| f.ordinary) => return Ok(None),
                // Admitted eyewear has null BloodClothingType and is always
                // dry. Clothing.updateWetness either skips worn items or
                // sets wetness to zero; this snapshot already reflects that.
                "updateWetness" if i.clothing_wetness == Some(0.0) => return Ok(None),
                "getWetness" if i.clothing_wetness.is_some() => number(i.clothing_wetness.unwrap()),
                "canBe3DRender" if i.clothing_wetness.is_some() => {
                    Object::Boolean(i.clothing_world_render)
                }
                "getWorldItem" => Object::Nil,
                "getFluidContainer" => {
                    if i.fluid.is_some() {
                        s.proxy(Kind::FluidContainer(id))?
                    } else {
                        Object::Nil
                    }
                }
                "isWorn" => Object::Boolean(snapshot.context.worn.iter().any(|(_, i)| *i == id)),
                "isEquipped" => Object::Boolean(equipped(id)),
                "IsClothing" => Object::Boolean(i.wear_location.is_some()),
                "IsInventoryContainer" => Object::Boolean(i.key_ring.is_some()),
                "getBodyLocation" => match &i.wear_location {
                    Some(location) => body_location(location)?,
                    None => Object::Nil,
                },
                "canBeEquipped" | "getClothingExtraSubmenu" => Object::Nil,
                "getClothingItem" if i.wear_location.is_some() => s.proxy(Kind::Item(id))?,
                "getClothingItem" => Object::Nil,
                "canBeRemote" if i.window_tool => Object::Boolean(false),

                // No timed job, active heating, or player recipe state is
                // installed in this naked, ordinary-item session.
                "getItemHeat" => number(1.0),
                "getJobDelta" => number(
                    s.timed
                        .current
                        .as_ref()
                        .filter(|a| a.item == id)
                        .map_or(0.0, |a| a.delta),
                ),
                "getJobType" => s
                    .timed
                    .current
                    .as_ref()
                    .filter(|a| a.item == id)
                    .map(|a| Object::str(&a.job_type))
                    .unwrap_or(Object::Nil),
                // zombie.inventory.InventoryItem.getMeltingTime:3569. This
                // float is initially zero, is not restored by InventoryItem
                // load, and no melting simulation runs for the admitted types.
                "getMeltingTime" => number(0.0),
                "isUnwanted"
                | "isNoRecipes"
                | "isFavouriteRecipeInput"
                | "hasBeenSeen"
                | "hasBeenHeard" => Object::Boolean(false),
                _ => return Err(unsupported(&format!("InventoryItem.{method}"))),
            }
        }
        Kind::Container(id) => {
            let floor = id == FLOOR;
            let resolved_id = if floor { snapshot.floor } else { Some(id) };
            let c = match resolved_id {
                Some(cid) => Some(s.container(cid)?),
                None => None,
            };
            let items = c.map_or(&[][..], |c| c.items.as_slice());
            match method {
                "getItems" => list(
                    items
                        .iter()
                        .map(|id| s.proxy(Kind::Item(*id)))
                        .collect::<R<_>>()?,
                ),
                "getItemsFromCategory" => {
                    let category = str_obj(&cf.get(1))?;
                    let mut result = Vec::new();
                    for id in items {
                        if s.item(*id)?.category == category {
                            result.push(s.proxy(Kind::Item(*id))?);
                        }
                    }
                    list(result)
                }
                "getDisplayType" if !floor && s.containing_item(id)?.is_some() => {
                    Object::str(&s.item(s.containing_item(id)?.unwrap())?.name)
                }
                "getType" | "getDisplayType" => {
                    Object::str(c.map_or("floor", |c| c.type_name.as_str()))
                }
                "getCapacityWeight" => number(c.map_or(0.0, |c| c.weight)),
                "getContentsWeight" => number(c.map_or(0.0, |c| c.contents_weight)),
                "getCapacity" => number(c.map_or(50, |c| c.capacity)),
                "getEffectiveCapacity" => number(c.map_or(50, |c| c.effective_capacity)),
                "getMaxWeight" => number(if id == snapshot.player {
                    snapshot.max_weight
                } else {
                    c.map_or(50, |c| c.capacity)
                }),
                "getParent" => {
                    if floor || s.containing_item(id)?.is_some() {
                        Object::Nil
                    } else if id == snapshot.player {
                        s.proxy(Kind::Player)?
                    } else {
                        s.proxy(Kind::Parent(id))?
                    }
                }
                "getContainingItem" => {
                    if floor {
                        Object::Nil
                    } else {
                        hand(s.containing_item(id)?)?
                    }
                }
                "getCustomName" | "getOpenSound" | "getCloseSound" | "getVehiclePart" => {
                    Object::Nil
                }
                "getOutermostContainer" => s.proxy(Kind::Container(if floor {
                    FLOOR
                } else {
                    s.outermost_container(id)?
                }))?,
                "isInside" => {
                    let target = proxy_kind(&cf.get(1));
                    let mut c = id;
                    let mut found = false;
                    let mut seen = HashSet::new();
                    while let Some(i) = s.containing_item(c)? {
                        if !seen.insert(c) {
                            return Err(unsupported("cyclic inventory snapshot"));
                        }
                        if target == Some(Kind::Item(i)) {
                            found = true;
                            break;
                        }
                        c = s.owner(i)?;
                    }
                    Object::Boolean(found)
                }
                "isEmpty" | "isEmptyOrUnwanted" => Object::Boolean(items.is_empty()),
                "contains" => {
                    let recurse = n > 2 && matches!(cf.get(2), Object::Boolean(true));
                    let ids = if recurse && !floor {
                        s.recursive_items(id)?
                    } else {
                        items.to_vec()
                    };
                    Object::Boolean(
                        matches!(proxy_kind(&cf.get(1)), Some(Kind::Item(i)) if ids.contains(&i)),
                    )
                }
                "haveThisKeyId" => {
                    let key = num_obj(&cf.get(1))?;
                    // Java ItemContainer.haveThisKeyId descends each key ring
                    // at its position in the outer inventory, before the next item.
                    let mut pending = if floor {
                        Vec::new()
                    } else {
                        s.container(id)?
                            .items
                            .iter()
                            .rev()
                            .copied()
                            .collect::<Vec<_>>()
                    };
                    let mut seen = HashSet::from([id]);
                    let mut found = None;
                    while let Some(item) = pending.pop() {
                        let i = s.item(item)?;
                        if i.key_id.is_some_and(|k| f64::from(k) == key) {
                            found = Some(item);
                            break;
                        }
                        if let Some(inner) = i.key_ring.filter(|_| {
                            !crate::zombie::inventory::runtime::item::is_material_bag(&i.full_type)
                        }) {
                            if !seen.insert(inner) {
                                return Err(unsupported("cyclic inventory snapshot"));
                            }
                            pending.extend(s.container(inner)?.items.iter().rev().copied());
                        }
                    }
                    hand(found)?
                }
                "getItemWithID" | "getItemById" => {
                    let id = num_obj(&cf.get(1))?;
                    hand(
                        items
                            .iter()
                            .copied()
                            .find(|i| s.item(*i).is_ok_and(|item| f64::from(item.id) == id)),
                    )?
                }
                "containsID" => Object::Boolean(items.iter().any(|id| {
                    s.item(*id)
                        .is_ok_and(|i| f64::from(i.id) == num_obj(&cf.get(1)).unwrap_or(f64::NAN))
                })),
                "getFirstTagEvalRecurse" | "getFirstTypeEvalRecurse" => {
                    if n != 3 {
                        return Err(unsupported("inventory predicate query arguments"));
                    }
                    let needle = if method == "getFirstTagEvalRecurse" {
                        registry_id(&cf.get(1))?
                    } else {
                        str_obj(&cf.get(1))?
                    };
                    let mut candidates = Vec::new();
                    for id in if floor {
                        Vec::new()
                    } else {
                        s.recursive_items(id)?
                    } {
                        let item = s.item(id)?;
                        let matches = if method == "getFirstTagEvalRecurse" {
                            item.tags.iter().any(|tag| {
                                tag.trim_start_matches("base:")
                                    == needle.trim_start_matches("base:")
                            })
                        } else {
                            // Original compareType supports slash-separated alternatives.
                            let name = item
                                .full_type
                                .split_once('.')
                                .map_or(item.full_type.as_str(), |(_, t)| t);
                            needle.split('/').any(|part| {
                                part == name || (needle.contains('.') && part == item.full_type)
                            })
                        };
                        if matches {
                            candidates.push(s.proxy(Kind::Item(id))?);
                        }
                    }
                    // No nested containers in the admitted arena. Evaluate
                    // actual Lua predicate on matching live proxies in list order.
                    drop(s);
                    for candidate in candidates {
                        let result =
                            thread.call_args(&cf.get(2), std::slice::from_ref(&candidate))?;
                        if matches!(result, Object::Boolean(true)) {
                            return Ok(Some(candidate));
                        }
                    }
                    return Ok(Some(Object::Nil));
                }
                "isInCharacterInventory" => {
                    Object::Boolean(s.outermost_container(id)? == snapshot.player)
                }
                "isVehicleSeat" => Object::Boolean(false),
                "isItemAllowed" | "hasRoomFor" | "isRemoveItemAllowed" => {
                    let arg = if method == "hasRoomFor" {
                        cf.get(2)
                    } else {
                        cf.get(1)
                    };
                    let Some(Kind::Item(item)) = proxy_kind(&arg) else {
                        return Err(unsupported(method));
                    };
                    let i = s.item(item)?;
                    let c = c.ok_or_else(|| unsupported("timed ground container"))?;
                    if method == "hasRoomFor" && proxy_kind(&cf.get(1)) != Some(Kind::Player) {
                        return Err(unsupported(method));
                    }
                    let mut allowed = timed::item_allowed(c, i);
                    if s.containing_item(id)?.is_some_and(|h| {
                        s.item(h).is_ok_and(|i| {
                            !crate::zombie::inventory::runtime::item::is_material_bag(&i.full_type)
                        })
                    }) {
                        allowed &= i.category == "Key"
                            || i.tags.iter().any(|t| {
                                t.trim_start_matches("base:")
                                    .eq_ignore_ascii_case("fitskeyring")
                            });
                    }
                    if let Some(inner) = i.key_ring {
                        allowed &= inner != id
                            && !s.recursive_items(inner)?.iter().any(|child| {
                                s.item(*child).is_ok_and(|item| item.key_ring == Some(id))
                            });
                    }
                    Object::Boolean(match method {
                        "hasRoomFor" => allowed
                            && crate::zombie::inventory::item_picker_roll::floating_point_correction(
                                c.weight,
                            ) + i.weight
                                <= c.effective_capacity as f32,
                        "isRemoveItemAllowed" => true, // ordinary furniture, no special removal callback
                        _ => allowed,
                    })
                }
                "isExplored" | "isExistYet" => Object::Boolean(true),
                "isLockedToCharacter" | "isOccupiedVehicleSeat" => Object::Boolean(false),
                "isDrawDirty" => Object::Boolean(s.dirty.contains(&id)),
                "setDrawDirty" => {
                    let value = boolean(&cf.get(1))?;
                    drop(s);
                    if value {
                        state.borrow_mut().dirty.insert(id);
                    } else {
                        state.borrow_mut().dirty.remove(&id);
                    }
                    return Ok(None);
                }
                "setExplored" if floor && boolean(&cf.get(1))? => return Ok(None),
                "removeItemsFromProcessItems" | "clear" if floor => return Ok(None),
                _ => return Err(unsupported(&format!("ItemContainer.{method}"))),
            }
        }
        Kind::Player => match method {
            "getBodyDamage" => s.proxy(Kind::BodyDamage)?,
            "getMoodles" => s.proxy(Kind::Moodles)?,
            "getStats" => s.proxy(Kind::Stats)?,
            "tooDarkToRead" => Object::Boolean(
                snapshot
                    .context
                    .too_dark_to_read
                    .ok_or_else(|| unsupported("square reading light not projected"))?,
            ),
            "isPrimaryHandItem"
            | "isSecondaryHandItem"
            | "isHandItem"
            | "isAttachedItem"
            | "isItemInBothHands"
            | "isEquipped"
            | "isEquippedClothing" => {
                let Some(Kind::Item(id)) = proxy_kind(&cf.get(1)) else {
                    return Err(unsupported(method));
                };
                let primary = snapshot.context.primary_hand == Some(id);
                let secondary = snapshot.context.secondary_hand == Some(id);
                Object::Boolean(match method {
                    "isPrimaryHandItem" => primary,
                    "isSecondaryHandItem" => secondary,
                    "isHandItem" => primary || secondary,
                    "isItemInBothHands" => primary && secondary,
                    "isEquipped" => equipped(id),
                    "isEquippedClothing" => snapshot.context.worn.iter().any(|(_, i)| *i == id),
                    _ => false,
                })
            }
            "getInventory" => s.proxy(Kind::Container(snapshot.player))?,
            "getMaxWeight" => number(snapshot.max_weight),
            "hasTrait" => {
                let name = registry_id(&cf.get(1))?;
                Object::Boolean(match name.trim_start_matches("base:") {
                    "dextrous" => snapshot.timed.dextrous,
                    "allthumbs" => snapshot.timed.all_thumbs,
                    "illiterate" => snapshot.context.illiterate,
                    "disorganized" => snapshot.context.disorganized,
                    _ => return Err(unsupported(&format!("timed trait {name}"))),
                })
            }
            // Controlled local character has no farming, corpse dragging,
            // gloves or instant timed-action debug mode.
            "isFarming"
            | "isDraggingCorpse"
            | "isWearingAwkwardGloves"
            | "isTimedActionInstant" => Object::Boolean(false),
            "getPerkLevel" => {
                let perk = cf.get(1);
                let Object::Userdata(u) = &perk else {
                    return Err(unsupported("expected Perk"));
                };
                let p = u
                    .as_any()
                    .downcast_ref::<super::exposer::JavaObject>()
                    .ok_or_else(|| unsupported("expected registered Perk"))?;
                if p.class.name != "zombie.characters.skills.PerkFactory$Perk" {
                    return Err(unsupported("expected Perk class"));
                }
                number(
                    snapshot
                        .perk_levels
                        .iter()
                        .find(|(name, _)| name.eq_ignore_ascii_case(p.id))
                        .map_or(0, |(_, level)| *level),
                )
            }
            // Fresh, un-restored LocalPlayer only. Original readBooks,
            // readLiterature, readPrintMedia and knownRecipes start empty
            // (IsoGameCharacter:10656,11561,14967,15005).
            "getAlreadyReadPages" => {
                str_obj(&cf.get(1))?;
                number(0)
            }
            "isLiteratureRead" | "isPrintMediaRead" => {
                str_obj(&cf.get(1))?;
                Object::Boolean(false)
            }
            "getKnownRecipes" => list(Vec::new()),
            "getPlayerNum" => number(0),
            "getX" | "getY" | "getZ" => {
                let [x, y, z] = snapshot
                    .position
                    .or_else(|| {
                        snapshot
                            .square
                            .map(|(x, y, z)| [x as f32, y as f32, z as f32])
                    })
                    .ok_or_else(|| unsupported("player without resolved position"))?;
                number(match method {
                    "getX" => x,
                    "getY" => y,
                    _ => z,
                })
            }
            "getCurrentSquare" | "getSquare" => {
                if snapshot.square.is_some() {
                    s.proxy(Kind::Square)?
                } else {
                    Object::Nil
                }
            }
            "getVehicle" => Object::Nil,
            "getPrimaryHandItem" => hand(snapshot.context.primary_hand)?,
            "getSecondaryHandItem" => hand(snapshot.context.secondary_hand)?,
            // IsoPlayer.nullifyAiming clears force aim, charging and aiming.
            // Project the mutation immediately to subsequent Lua getters and
            // let the host commit it to the authoritative player.
            "nullifyAiming" => {
                drop(s);
                let mut s = state.borrow_mut();
                if let Some(snapshot) = &mut s.snapshot {
                    snapshot.context.aiming = false;
                }
                s.nullify_aiming_requested = true;
                return Ok(None);
            }
            // Scope: same square, no adjacent look selection.
            "getDir" => Object::Nil,
            "getWornItems" => s.proxy(Kind::WornItems)?,
            "getWornItem" => {
                let location = registry_id(&cf.get(1))?;
                hand(
                    snapshot
                        .context
                        .worn
                        .iter()
                        .find(|(loc, _)| {
                            loc.trim_start_matches("base:")
                                .eq_ignore_ascii_case(location.trim_start_matches("base:"))
                        })
                        .map(|(_, id)| *id),
                )?
            }
            "isKnownPoison" | "hasReadMap" | "isAsleep" => Object::Boolean(false),
            "isAiming" => Object::Boolean(snapshot.context.aiming),
            "isLocalPlayer" => Object::Boolean(true),
            "getJoypadBind" => number(-1),
            "isInvPageDirty" => Object::Boolean(s.inv_dirty),
            "setInvPageDirty" => {
                let v = boolean(&cf.get(1))?;
                drop(s);
                state.borrow_mut().inv_dirty = v;
                return Ok(None);
            }
            _ => return Err(unsupported(&format!("IsoPlayer.{method}"))),
        },
        Kind::ScriptItem(index) => {
            let client = statics
                .state
                .client
                .borrow()
                .clone()
                .ok_or_else(|| unsupported("script client unavailable"))?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| unsupported("item scripts unavailable"))?;
            let script = shared
                .scripts
                .items
                .get(index)
                .ok_or_else(|| unsupported("stale item script"))?;
            match method {
                "isItemType" => {
                    let t = registry_id(&cf.get(1))?;
                    let name = script
                        .unported
                        .iter()
                        .rev()
                        .find(|(key, _)| key == "itemtype")
                        .map(|(_, v)| v.trim().to_ascii_lowercase())
                        .ok_or_else(|| unsupported("script ItemType"))?;
                    Object::Boolean(
                        name.trim_start_matches("base:") == t.trim_start_matches("base:"),
                    )
                }
                "getReplaceWhenUnequip" => script_text(script, "replaceWhenUnequip")?,
                "isCantEat" => script_bool(script, "cantEat")?,
                "getOpeningRecipe" => script_text(script, "openingRecipe")?,
                "getFullName" => Object::str(&format!("{}.{}", script.module, script.name)),
                "getName" => Object::str(&script.name),
                "hasResearchableRecipes" => {
                    Object::Boolean(!explicit_research_names(script).is_empty())
                }
                "getResearchableRecipes"
                    if proxy_kind(&cf.get(1)) == Some(Kind::Player) && (n == 2 || n == 3) =>
                {
                    research_recipes(
                        shared,
                        script,
                        snapshot,
                        if n == 3 { boolean(&cf.get(2))? } else { true },
                    )?
                }
                _ => return Err(unsupported(&format!("ScriptItem.{method}"))),
            }
        }
        Kind::Stats => match method {
            "get" if registry_id(&cf.get(1)).is_ok_and(|v| v.eq_ignore_ascii_case("thirst")) => {
                number(snapshot.context.thirst)
            }
            _ => return Err(unsupported(&format!("Stats.{method}"))),
        },
        Kind::FluidContainer(id) => {
            let f = s
                .item(id)?
                .fluid
                .as_ref()
                .ok_or_else(|| unsupported("missing fluid component"))?;
            match method {
                "getAmount" | "getFluidAmount" => number(f.amount),
                "getCapacity" => number(f.capacity),
                "getFilledRatio" => number(f.filled_ratio),
                "isEmpty" => Object::Boolean(f.amount == 0.0),
                "canPlayerEmpty" => Object::Boolean(f.can_player_empty),
                "isMultiTileMoveable" | "isTaintedStatusKnown" => Object::Boolean(false),
                "isWaterSource" | "isWaterOnlySource" => Object::Boolean(
                    f.amount != 0.0
                        && matches!(f.fluid_type.as_deref(), Some("Water" | "CarbonatedWater")),
                ),
                "getPrimaryFluid" => match f.fluid_type.as_deref() {
                    Some("Water") => s.proxy(Kind::FluidWater)?,
                    Some("CarbonatedWater") => s.proxy(Kind::FluidCarbonatedWater)?,
                    None => Object::Nil,
                    _ => return Err(unsupported("unprojected primary fluid")),
                },
                "getProperties" => s.proxy(Kind::FluidProperties(id))?,
                "getCustomDrinkSound" => Object::str(&f.custom_drink_sound),
                "contains" => Object::Boolean(
                    f.amount != 0.0
                        && matches!(
                            (f.fluid_type.as_deref(), proxy_kind(&cf.get(1))),
                            (Some("Water"), Some(Kind::FluidWater))
                                | (Some("CarbonatedWater"), Some(Kind::FluidCarbonatedWater))
                        ),
                ),
                _ => return Err(unsupported(&format!("FluidContainer.{method}"))),
            }
        }
        Kind::FluidProperties(id) => {
            let f = s
                .item(id)?
                .fluid
                .as_ref()
                .ok_or_else(|| unsupported("missing fluid properties"))?;
            match method {
                "getHungerChange" => number(0),
                "getThirstChange" => number(if f.raw_amount > 0.0 {
                    -0.5f32 * f.raw_amount
                } else {
                    0.0
                }),
                _ => return Err(unsupported(&format!("SealedFluidProperties.{method}"))),
            }
        }
        Kind::FluidWater
        | Kind::FluidCarbonatedWater
        | Kind::FluidBleach
        | Kind::FluidTaintedWater => {
            let (name, ordinal) = match kind {
                Kind::FluidWater => ("Water", 0),
                Kind::FluidCarbonatedWater => ("CarbonatedWater", 16),
                Kind::FluidBleach => ("Bleach", 10),
                _ => ("TaintedWater", 3),
            };
            match method {
                "getFluidTypeString" => Object::str(name),
                "getFluidType" => {
                    let _ = ordinal;
                    let env = thread.get_environment();
                    let table = get(&env, "FluidType")?;
                    return thread.tableget(&table, &Object::str(name)).map(Some);
                }
                "isCategory" => Object::Boolean(
                    matches!(kind, Kind::FluidWater | Kind::FluidCarbonatedWater)
                        && matches!(cf.get(1).java_to_string().as_str(), "Water" | "Beverage"),
                ),
                _ => return Err(unsupported(&format!("Fluid.{method}"))),
            }
        }
        Kind::BodyDamage => match method {
            "getBodyParts" => {
                if snapshot.context.body_parts.len() != 17 {
                    return Err(unsupported("live BodyDamage parts unavailable"));
                }
                list(
                    (0..17)
                        .map(|index| s.proxy(Kind::BodyPart(index)))
                        .collect::<R<_>>()?,
                )
            }
            "getBodyPart" => s.proxy(Kind::BodyPart(body_part_index(&cf.get(1))?))?,
            _ => return Err(unsupported(&format!("BodyDamage.{method}"))),
        },
        Kind::Moodles => match method {
            "getMoodleLevel" => {
                let id = registry_id(&cf.get(1))?;
                if id.trim_start_matches("base:") != "foodeaten" {
                    return Err(unsupported(&format!("unprojected MoodleType {id}")));
                }
                number(snapshot.context.food_eaten)
            }
            _ => return Err(unsupported(&format!("Moodles.{method}"))),
        },
        Kind::BodyPart(index) => {
            let part = snapshot
                .context
                .body_parts
                .get(index)
                .ok_or_else(|| unsupported("body part unavailable"))?;
            match method {
                "scratched" => Object::Boolean(part.scratched),
                "deepWounded" | "isDeepWounded" => Object::Boolean(part.deep_wounded),
                "bitten" => Object::Boolean(part.bitten),
                "stitched" => Object::Boolean(part.stitched),
                "bleeding" => Object::Boolean(part.bleeding),
                "bandaged" => Object::Boolean(part.bandaged),
                "isBurnt" => Object::Boolean(part.burnt),
                "getFractureTime" => number(part.fracture_time),
                "getSplintFactor" => number(part.splint_factor),
                "getType" => body_part_enum(statics, index)?,
                _ => return Err(unsupported(&format!("BodyPart.{method}"))),
            }
        }
        Kind::Cell => match method {
            // IsoCell.setDrag:2558-2577 always emits SetDragItem, even
            // when the previous drag is nil. World building is not ported;
            // the supported local slot is always empty.
            "setDrag" if n == 3 && cf.get(1).is_nil() && num_obj(&cf.get(2))? == 0.0 => {
                drop(s);
                let env = thread.get_environment();
                let event = get(&env, "triggerEvent")?;
                thread.call_args(
                    &event,
                    &[Object::str("SetDragItem"), Object::Nil, number(0)],
                )?;
                return Ok(None);
            }
            "getDrag" if n == 2 && num_obj(&cf.get(1))? == 0.0 => Object::Nil,
            "getGridSquare" => {
                let xyz = (
                    num_obj(&cf.get(1))? as i32,
                    num_obj(&cf.get(2))? as i32,
                    num_obj(&cf.get(3))? as i32,
                );
                if snapshot.square == Some(xyz) {
                    s.proxy(Kind::Square)?
                } else {
                    Object::Nil
                }
            }
            _ => return Err(unsupported(&format!("IsoCell.{method}"))),
        },
        Kind::Square => match method {
            "DistToProper" if proxy_kind(&cf.get(1)) == Some(Kind::Square) => number(0),
            "getX" | "getY" | "getZ" => {
                let (x, y, z) = snapshot
                    .square
                    .ok_or_else(|| unsupported("unresolved square"))?;
                number(match method {
                    "getX" => x,
                    "getY" => y,
                    _ => z,
                })
            }
            "getObjects" => {
                let mut parents = Vec::new();
                for &id in &snapshot.accessible {
                    if s.containing_item(id)?.is_none() {
                        parents.push(s.proxy(Kind::Parent(id))?);
                    }
                }
                list(parents)
            }
            "getWorldObjects" | "getStaticMovingObjects" => list(Vec::new()),
            "getVehicleContainer" => Object::Nil,
            "canReachTo" => Object::Boolean(proxy_kind(&cf.get(1)) == Some(Kind::Square)),
            _ => return Err(unsupported(&format!("IsoGridSquare.{method}"))),
        },
        Kind::Parent(id) => {
            s.container(id)?;
            match method {
                "getContainerCount" => number(1),
                "getContainer" => s.proxy(Kind::Container(id))?,
                "getContainerByIndex" if num_obj(&cf.get(1))? == 0.0 => {
                    s.proxy(Kind::Container(id))?
                }
                "getSquare" if snapshot.accessible.contains(&id) => s.proxy(Kind::Square)?,
                "getSquare" => return Err(unsupported("square of out-of-range furniture")),
                // Only ordinary furniture; no fire, corpse, lock, appliance
                // or special sprite interaction is exposed by discovery.
                "isFireInteractionObject" | "isPropaneBBQ" => Object::Boolean(false),
                // Generic furniture projection has no custom object name;
                // CCampfireSystem only tests for the excluded Campfire name.
                "getName" => Object::Nil,
                "getSprite" => Object::Nil,
                // zombie.iso.IsoObject.setHighlighted/setOutlineHighlight/
                // setOutlineHlAttached/setOutlineHighlightCol/setHighlightColor.
                // Preserve the local player's actual flags/colors. The default
                // RenderContainerHighlight debug option is true (Terrain.java).
                // The FBO registration/outline drawing belongs to the world renderer.
                "setHighlighted"
                | "setOutlineHighlight"
                | "setOutlineHlAttached"
                | "setOutlineHighlightCol"
                | "setHighlightColor" => {
                    if num_obj(&cf.get(1))? != 0.0 {
                        return Err(unsupported("nonlocal object highlight"));
                    }
                    let mut h = s.highlights.get(&id).copied().unwrap_or_default();
                    match method {
                        "setHighlighted" if n == 3 || n == 4 => {
                            h.highlighted = boolean(&cf.get(2))?;
                            h.render_once = if n == 4 { boolean(&cf.get(3))? } else { true };
                        }
                        "setOutlineHighlight" if n == 3 => h.outline = boolean(&cf.get(2))?,
                        "setOutlineHlAttached" if n == 3 => {
                            h.outline_attached = boolean(&cf.get(2))?
                        }
                        "setOutlineHighlightCol" if n == 6 => {
                            // zombie.core.Color.colorToABGR: clamp, multiply,
                            // truncate, pack RGBA into little-endian ABGR.
                            let mut packed = 0u32;
                            for j in 0..4 {
                                let v = num_obj(&cf.get(2 + j))? as f32;
                                packed |= ((v.clamp(0.0, 1.0) * 255.0) as u32) << (j * 8);
                            }
                            h.outline_abgr = packed;
                        }
                        "setHighlightColor" if n == 3 => {
                            let Object::Userdata(u) = cf.get(2) else {
                                return Err(unsupported("object highlight ColorInfo"));
                            };
                            let c = u.as_any().downcast_ref::<crate::zombie::core::textures::color_info::ColorInfo>()
                                .ok_or_else(|| unsupported("object highlight ColorInfo"))?;
                            h.color = [c.r.get(), c.g.get(), c.b.get(), c.a.get()];
                        }
                        _ => return Err(unsupported("object highlight overload")),
                    }
                    drop(s);
                    state.borrow_mut().highlights.insert(id, h);
                    return Ok(None);
                }
                _ => return Err(unsupported(&format!("IsoObject.{method}"))),
            }
        }
    };
    Ok(Some(value))
}

#[cfg(test)]
mod shared_timing_tests {
    use super::InventoryTiming;
    #[test]
    fn original_adjust_max_time_factors_and_instant_branch() {
        let timing = InventoryTiming {
            unhappy: 2,
            drunk: 1,
            hand_pain: 60.0,
            time_modifier: 1.25,
            ..Default::default()
        };
        assert!((timing.adjust_max_time(170.0).unwrap() - 478.125).abs() < 1e-8);
        assert_eq!(timing.adjust_max_time(1.0).unwrap(), 1.0);
        assert!(InventoryTiming {
            time_modifier: 0.0,
            ..timing
        }
        .adjust_max_time(170.0)
        .is_err());
    }
}
