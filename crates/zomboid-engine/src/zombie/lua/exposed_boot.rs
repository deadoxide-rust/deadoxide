//! The exposed API the game's boot events reach (OnLoadSoundBanks, OnGameBoot, OnGameStateEnter; measured with a
//! counting probe, docs/COMPATIBILITY.md): the sound bank and script manager globals, the character registries the
//! OnGameBoot handlers fill (ObservationFactory, SurvivorFactory's names, SurvivorDesc's colours), the trait and
//! profession definitions, PerkFactory's names, `instanceof`, TermsOfServiceState, Core's screen size and terms
//! version, and the UIElement a Lua window makes. Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    arg_count_error, core, core_size, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float,
    ret_int, ret_str, singleton, string_arg, this, translator_get_text, type_error, ud, want_args,
    with_this, ArrayListObject, ScriptManagerObject,
};
use super::exposed_table::{CLASSES, JAVA_CLASSES};
use super::exposer::Static;
use super::exposer::{class_named, Fail, Imp, JavaObject, JavaStatics, Ret};
use crate::java::float_to_string;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_util::type_name;
use crate::se::krka::kahlua::vm::object::{classes, JavaClass, Object, Throwable, Userdata};
use crate::zombie::characters::iso_survivor::{add_item, CharacterInventory, IsoSurvivor};
use crate::zombie::characters::survivor_desc::SurvivorDesc;
use crate::zombie::characters::survivor_factory::SurvivorFactory;
use crate::zombie::characters::traits::observation_factory::ObservationFactory;
use crate::zombie::characters::worn_items::body_locations::BodyLocationGroup;
use crate::zombie::core::color::Color;
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::core::textures::color_info::ColorInfo;
use crate::zombie::game_states::terms_of_service_state::TermsOfServiceState;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::inventory_item_factory::CreatedItem;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

static COLOR_CLASS: JavaClass = JavaClass {
    name: "zombie.core.Color",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};

/// zombie.core.Color as a Lua value.
pub struct ColorObject(pub RefCell<Color>);

impl Userdata for ColorObject {
    fn class(&self) -> &'static JavaClass {
        &COLOR_CLASS
    }
    /// zombie.core.Color.toString: `"Color (" + r + "," + g + "," + b + "," + a + ")"`.
    fn java_to_string(&self) -> String {
        let c = self.0.borrow();
        format!(
            "Color ({},{},{},{})",
            float_to_string(c.r),
            float_to_string(c.g),
            float_to_string(c.b),
            float_to_string(c.a)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.core.ImmutableColor as a Lua value.
pub struct ImmutableColorObject(pub ImmutableColor);

impl Userdata for ImmutableColorObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.ImmutableColor")
    }
    /// zombie.core.ImmutableColor.toString: `"ImmutableColor (" + r + "," + g + "," + b + "," + a + ")"`.
    fn java_to_string(&self) -> String {
        let c = &self.0;
        format!(
            "ImmutableColor ({},{},{},{})",
            float_to_string(c.r),
            float_to_string(c.g),
            float_to_string(c.b),
            float_to_string(c.a)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// ObservationFactory.observationMap (a java.util.HashMap) as a Lua value: the factory's state lives in it.
/// AbstractMap.toString is not reproduced (its values print identity hashes); this prints Object.toString.
#[derive(Default)]
pub struct ObservationMapObject(pub RefCell<ObservationFactory>);

impl Userdata for ObservationMapObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.util.HashMap")
    }
    fn java_to_string(&self) -> String {
        format!("java.util.HashMap@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.gameStates.TermsOfServiceState as a Lua value.
#[derive(Default)]
pub struct TermsOfServiceStateObject(pub RefCell<TermsOfServiceState>);

impl Userdata for TermsOfServiceStateObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.gameStates.TermsOfServiceState")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.gameStates.TermsOfServiceState@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The ObservationFactory state (the object in ObservationFactory.observationMap).
fn observations(s: &Rc<JavaStatics>) -> Result<Rc<dyn Userdata>, Fail> {
    match s.field(
        "zombie.characters.traits.ObservationFactory",
        "observationMap",
    ) {
        Object::Userdata(u) if u.as_any().is::<ObservationMapObject>() => Ok(u),
        _ => Err(npe()),
    }
}

/// `list.add(o)` on the ArrayList a public static field `class.field` holds.
fn add_to_static_list(s: &Rc<JavaStatics>, class: &str, field: &str, o: Object) -> Ret {
    match s.field(class, field) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<ArrayListObject>() {
            Some(l) => {
                l.0.borrow_mut().push(o);
                Ok(0)
            }
            None => Err(npe()),
        },
        _ => Err(npe()),
    }
}

/// zombie.characters.SurvivorDesc as a Lua value.
pub struct SurvivorDescObject(
    pub RefCell<SurvivorDesc>,
    pub Rc<super::exposed_inventory_item::WornItemsObject>,
);

pub struct MenuLocationObject {
    pub class_name: &'static str,
    pub id: String,
}
impl Userdata for MenuLocationObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class_name)
    }
    fn java_to_string(&self) -> String {
        self.id.clone()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub struct MenuClothingItemObject {
    pub full_type: String,
    pub body_location: String,
    pub display_name: String,
    pub asset: Option<crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem>,
    pub visual: Rc<RefCell<ItemVisual>>,
    /// InventoryItem.texture
    pub texture: Option<crate::zombie::core::textures::texture::TextureRef>,
}
impl Userdata for MenuClothingItemObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.inventory.types.Clothing")
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}:zombie.inventory.types.Clothing@{:x}",
            self.full_type,
            hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub struct MenuItemVisualObject {
    pub visual: Rc<RefCell<ItemVisual>>,
    pub asset: Option<crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem>,
}
impl Userdata for MenuItemVisualObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.skinnedmodel.visual.ItemVisual")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.core.skinnedmodel.visual.ItemVisual@{:x}",
            hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub struct MenuClothingAssetObject(
    pub crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem,
);
impl Userdata for MenuClothingAssetObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.skinnedmodel.population.ClothingItem")
    }
    fn java_to_string(&self) -> String {
        self.0.mame.clone().unwrap_or_default()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub(super) fn body_location_arg(cf: &FrameRef, i: i32) -> Result<ResourceLocation, Fail> {
    let id = match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<MenuLocationObject>()
            .filter(|o| o.class_name == "zombie.scripting.objects.ItemBodyLocation")
            .map(|o| o.id.clone())
            .or_else(|| {
                u.as_any()
                    .downcast_ref::<JavaObject>()
                    .filter(|o| o.class.name == "zombie.scripting.objects.ItemBodyLocation")
                    .map(|o| o.id.to_string())
            })
            .ok_or_else(npe)?,
        Object::Nil => return Err(npe()),
        o => return Err(type_error("ItemBodyLocation", &o)),
    };
    ResourceLocation::of(&id).map_err(|_| npe())
}

/// zombie.inventory.ItemContainer.AddItem(String) on a character's inventory
/// (zombie::characters::iso_survivor::add_item); the (String, float) overload is not ported, AddItem(InventoryItem) is
/// `exposed_item_container`'s.
pub(super) fn add_item_of_type(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Result<i32, Fail> {
    let client = s.state.client.borrow().clone();
    let (Some(client), 2, Object::String(_)) = (client, n, cf.get(1)) else {
        return Err(Fail::Lua(Throwable::runtime(
            "not ported: ItemContainer.AddItem with these arguments or without a client's startup",
        )));
    };
    let item_type = string_arg(cf, 1)?.ok_or_else(npe)?;
    let me = this::<ItemContainerObject>(cf)?;
    let me = me
        .as_any()
        .downcast_ref::<ItemContainerObject>()
        .ok_or_else(npe)?;
    let item = add_item(
        &client,
        &mut client.rand_standard.borrow_mut(),
        &mut s.state.outfit_rng.borrow_mut(),
        &me.inventory,
        &item_type,
    )
    .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
    match item {
        Some(i) => ret(cf, ud(Rc::new(InventoryItemObject(i)))),
        None => ret(cf, Object::Nil),
    }
}

/// zombie.scripting.objects.ItemBodyLocation.get: the registry's own object (a Lua table key), null when absent.
pub(super) fn body_location_object(s: &JavaStatics, location: &ResourceLocation) -> Object {
    registry_object(s, "zombie.scripting.objects.ItemBodyLocation", location)
}

/// zombie.scripting.objects.Registry.get: the constant of `class` registered at a location, null when absent.
fn registry_object(s: &JavaStatics, class: &str, location: &ResourceLocation) -> Object {
    let spec = CLASSES
        .iter()
        .find(|spec| JAVA_CLASSES[usize::from(spec.class)].name == class);
    for (field, value) in spec.map_or(&[][..], |spec| spec.statics) {
        if let Static::Object(of, registered) = value {
            if JAVA_CLASSES[usize::from(*of)].name == class
                && ResourceLocation::of(registered).ok().as_ref() == Some(location)
            {
                return s.field(class, field);
            }
        }
    }
    Object::Nil
}

/// `Registries.X.get(ResourceLocation)` of argument 0
pub(super) fn registry_get(s: &Rc<JavaStatics>, cf: &FrameRef, class: &str) -> super::exposer::Ret {
    let id = resource_location_id(cf, 0)?;
    let at = ResourceLocation::of(&id).map_err(Throwable::runtime)?;
    super::exposed_methods::ret(cf, registry_object(s, class, &at))
}

/// The ResourceLocation of a body location's id object (an ItemBodyLocation registry entry), as body_location_arg.
fn location_object_id(o: &Object) -> Option<ResourceLocation> {
    let Object::Userdata(u) = o else {
        return None;
    };
    let id = u
        .as_any()
        .downcast_ref::<MenuLocationObject>()
        .filter(|o| o.class_name == "zombie.scripting.objects.ItemBodyLocation")
        .map(|o| o.id.clone())
        .or_else(|| {
            u.as_any()
                .downcast_ref::<JavaObject>()
                .filter(|o| o.class.name == "zombie.scripting.objects.ItemBodyLocation")
                .map(|o| o.id.to_string())
        })?;
    ResourceLocation::of(&id).ok()
}

/// zombie.characters.WornItems.WornItems.setItem over the menu descriptor's worn list (group "Human", as
/// SurvivorDesc's `new WornItems(BodyLocations.getGroup("Human"))`): drop the item at that location unless it is a
/// multi-item one, drop every item at a location exclusive with it, then (item non-null) `remove(item)` and insert
/// it before the first item whose location comes later in the group. A location the group does not hold is a
/// NullPointerException in isMultiItem / isExclusive, as in the original; the group's indexOf gives -1 for it.
/// `remove(item)` compares identity: the menu item's visual is shared by every copy of one item.
pub(super) fn worn_set_item<T>(
    group: &BodyLocationGroup,
    entries: &mut Vec<(ResourceLocation, T)>,
    location: ResourceLocation,
    item: Option<T>,
    same: impl Fn(&T, &T) -> bool,
) -> Result<(), Fail> {
    let find = |r: &ResourceLocation| {
        group
            .locations
            .borrow()
            .iter()
            .find(|l| location_object_id(&l.id).as_ref() == Some(r))
            .cloned()
    };
    let index_of = |r: &ResourceLocation| {
        group
            .locations
            .borrow()
            .iter()
            .position(|l| location_object_id(&l.id).as_ref() == Some(r))
            .map_or(-1, |i| i as i32)
    };
    let here = find(&location).ok_or_else(npe)?;
    if !here.multi_item.get() {
        if let Some(i) = entries.iter().position(|(where_, _)| where_ == &location) {
            entries.remove(i);
        }
    }
    let mut i = 0;
    while i < entries.len() {
        let exclusive = find(&location)
            .ok_or_else(npe)?
            .exclusive
            .borrow()
            .iter()
            .any(|x| location_object_id(x).as_ref() == Some(&entries[i].0));
        if exclusive {
            entries.remove(i);
        } else {
            i += 1;
        }
    }
    if let Some(item) = item {
        if let Some(i) = entries.iter().position(|(_, worn)| same(worn, &item)) {
            entries.remove(i);
        }
        let at = index_of(&location);
        let insert_at = entries
            .iter()
            .position(|(where_, _)| index_of(where_) > at)
            .unwrap_or(entries.len());
        entries.insert(insert_at, (location, item));
    }
    Ok(())
}

/// The ClothingItem asset of every item script (`Item.getClothingItemAsset`), loaded once.
pub(super) fn load_clothing_assets(s: &JavaStatics) -> Result<(), Fail> {
    if s.state.menu_clothing_assets.borrow().is_some() {
        return Ok(());
    }
    let error = |e: String| Fail::Lua(Throwable::runtime(format!("clothing registry: {e}")));
    let client = s.state.client.borrow().clone();
    let client = client.ok_or_else(|| error("no client".into()))?;
    let shared = client.shared.get();
    let shared = shared.ok_or_else(|| error("before ScriptManager.Load".into()))?;
    let loaded = crate::zombie::inventory::runtime::world::Scripts::new_with_clothing(
        &shared.scripts,
        &client.root,
    )
    .map_err(|e| error(e.to_string()))?;
    let assets = (0..shared.scripts.items.len())
        .map(|i| loaded.clothing_item(i).cloned())
        .collect();
    *s.state.menu_clothing_assets.borrow_mut() = Some((assets, loaded.decals.clone()));
    Ok(())
}

pub(super) fn pick_menu_item_visual(
    visual: &mut ItemVisual,
    asset: &crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem,
    rng: &mut crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng,
    decals: Option<&crate::zombie::core::skinnedmodel::population::clothing_decals::ClothingDecals>,
    no_black_clothes: bool,
) -> Result<(), String> {
    let mut live = crate::zombie::inventory::runtime::visual::Visual::default();
    live.full_type.clone_from(&visual.full_type);
    live.clothing_item_name
        .clone_from(&visual.clothing_item_name);
    live.alternate_model_name
        .clone_from(&visual.alternate_model_name);
    live.pick_uninitialized_values(asset, rng, decals, no_black_clothes)?;
    visual.hue = live.hue;
    visual.tint = live
        .tint
        .map(|c| [c.r, c.g, c.b].map(|v| (v * 255.0) as i32 & 0xff));
    visual.base_texture = live.base_texture;
    visual.texture_choice = live.texture_choice;
    visual.decal = live.decal;
    Ok(())
}

fn clothing_asset_textures(cf: &FrameRef, texture_choices: bool) -> Ret {
    let asset = this::<MenuClothingAssetObject>(cf)?;
    let asset = &asset
        .as_any()
        .downcast_ref::<MenuClothingAssetObject>()
        .ok_or_else(npe)?
        .0;
    let values = if texture_choices {
        &asset.texture_choices
    } else {
        &asset.base_textures
    };
    ret(
        cf,
        ud(Rc::new(ArrayListObject(RefCell::new(
            values.iter().map(|v| Object::str(v)).collect(),
        )))),
    )
}

impl SurvivorDescObject {
    /// The descriptor's worn items with their types and body locations, in the order WornItems stores its slots.
    pub(crate) fn menu_worn_items(&self) -> Vec<super::character_spawn::SelectedWorn> {
        match &*self.1 {
            super::exposed_inventory_item::WornItemsObject::Descriptor(items) => items
                .borrow()
                .iter()
                .map(|(location, item)| super::character_spawn::SelectedWorn {
                    full_type: item.full_type.clone(),
                    body_location: location.to_string(),
                    visual: item.visual.borrow().clone(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The descriptor's real menu outfit, in the order WornItems stores its slots.
    pub(crate) fn menu_worn_visuals(&self) -> Vec<ItemVisual> {
        match &*self.1 {
            super::exposed_inventory_item::WornItemsObject::Descriptor(items) => items
                .borrow()
                .iter()
                .map(|(_, item)| item.visual.borrow().clone())
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Userdata for SurvivorDescObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.characters.SurvivorDesc")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.characters.SurvivorDesc@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.characters.IsoSurvivor as a Lua value: the survivor, its `descriptor` (the SurvivorDesc value it was made
/// with) and its `inventory` (one ItemContainer value, so `getInventory` returns the same object each time).
pub struct IsoSurvivorObject {
    pub survivor: RefCell<IsoSurvivor>,
    pub descriptor: Rc<dyn Userdata>,
    pub inventory: Rc<ItemContainerObject>,
}

impl Userdata for IsoSurvivorObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.characters.IsoSurvivor")
    }
    /// IsoMovingObject.toString: `getSimpleName() + "{  Name:" + getName() + ",  ID:" + getID() + " }"` (IsoObject.name
    /// is null).
    fn java_to_string(&self) -> String {
        format!(
            "IsoSurvivor{{  Name:null,  ID:{} }}",
            self.survivor.borrow().id
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A character's zombie.inventory.ItemContainer as a Lua value (`parent_id`: its parent's IsoMovingObject id).
pub struct ItemContainerObject {
    pub inventory: Rc<RefCell<CharacterInventory>>,
    pub parent_id: i32,
}

impl Userdata for ItemContainerObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.inventory.ItemContainer")
    }
    /// ItemContainer.toString: `"ItemContainer:[type:" + getType() + ", parent:" + getParent() + "]"` (type "none").
    fn java_to_string(&self) -> String {
        format!(
            "ItemContainer:[type:none, parent:IsoSurvivor{{  Name:null,  ID:{} }}]",
            self.parent_id
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The classes `create_item` makes (not exposed here: their tables are not ported).
static HAND_WEAPON: JavaClass = JavaClass {
    name: "zombie.inventory.types.HandWeapon",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};
static COMBO_ITEM: JavaClass = JavaClass {
    name: "zombie.inventory.types.ComboItem",
    superclass: Some(&classes::OBJECT),
    interfaces: &[],
};

/// An InventoryItem `create_item` made, as a Lua value.
pub struct InventoryItemObject(pub CreatedItem);

impl Userdata for InventoryItemObject {
    fn class(&self) -> &'static JavaClass {
        match self.0.item_type {
            ItemType::Weapon => &HAND_WEAPON,
            _ => &COMBO_ITEM,
        }
    }
    /// InventoryItem.toString: `getFullType() + ":" + super.toString()`
    fn java_to_string(&self) -> String {
        format!(
            "{}:{}@{:x}",
            self.0.full_type,
            self.class().name,
            hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// SurvivorFactory's add*name: the translated `prefix + name` (Java string concatenation: null is "null")
/// appended to the static list `field`.
fn survivor_name(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, prefix: &str, field: &str) -> Ret {
    static_args(n, 1)?;
    let name = string_arg(cf, 0)?;
    let text = translator_get_text(
        s,
        &format!("{prefix}{}", name.as_deref().unwrap_or("null")),
        &[],
    )?;
    add_to_static_list(
        s,
        "zombie.characters.SurvivorFactory",
        field,
        Object::str(&text),
    )
}

/// A ColorInfo parameter, or null for nil.
pub(super) fn color_info_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<ColorInfo>() => Ok(Some(u)),
        o => Err(type_error("ColorInfo", &o)),
    }
}

/// A parameter of a registry class (`class`, `simple` its simple name) whose constants are JavaObjects: the
/// object, or None for nil.
fn registry_arg(
    cf: &FrameRef,
    i: i32,
    class: &str,
    simple: &str,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.class().name == class => Ok(Some(u)),
        o => Err(type_error(simple, &o)),
    }
}

/// LuaManager.GlobalObject.getClassSimpleName: `object.getClass().getSimpleName()`, the class name after the
/// package and the enclosing classes (an anonymous or local class is not ported).
fn class_simple_name(class: &JavaClass) -> &'static str {
    let name = class.name;
    name.rsplit(['.', '$']).next().unwrap_or(name)
}

/// zombie.Lua.LuaManager.GlobalObject.instof (`instanceof`) for the objects the port has: false for null; a name
/// in the exposer's typeMap (each exposed class by the text after the last '.' of `Class.toString()`, plus
/// "function" and "table") is `isInstance`; else the LuaClosure / LuaJavaInvoker / KahluaTableImpl names. A userdata's
/// superclasses and interfaces are `CLASS_SUPERS`'.
fn instance_of_name(o: &Object, name: &str) -> bool {
    match o {
        Object::Closure(_) => name == "function" || name == "LuaClosure",
        Object::Table(_) => name == "table" || name == "KahluaTableImpl",
        Object::Function(f) => {
            name == "LuaJavaInvoker"
                && f.class().name == "se.krka.kahlua.integration.expose.LuaJavaInvoker"
        }
        Object::Userdata(u) => {
            let class = u.class().name;
            class.rsplit('.').next() == Some(name) || class_supers(class).any(|s| s == name)
        }
        _ => false,
    }
}

/// Per class Lua can hold, the exposed names of its superclasses and interfaces: LuaJavaClassExposer.typeMap as the
/// original answers (case luasupers; the file is that case's Java output).
pub const CLASS_SUPERS: &str = include_str!("class_supers.txt");

fn class_supers(class: &str) -> impl Iterator<Item = &'static str> {
    static ROWS: std::sync::OnceLock<std::collections::HashMap<&str, &str>> =
        std::sync::OnceLock::new();
    let rows = ROWS.get_or_init(|| {
        let rows = CLASS_SUPERS.lines();
        rows.filter_map(|l| l.split_once(' ')).collect()
    });
    rows.get(class)
        .copied()
        .unwrap_or_default()
        .split_whitespace()
}

/// The written ones of LuaManager.GlobalObject's global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.isQuitCooldown: no connected players in the offline main menu.
        "isQuitCooldown" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_bool(cf, false)
        },
        // LuaManager.GlobalObject.setGameSpeed: UIManager.getSpeedControls() is null in the menu.
        "setGameSpeed" => |_, _, cf, n| {
            static_args(n, 1)?;
            int_arg(cf, 0)?;
            Ok(0)
        },
        "pauseSoundAndMusic" => |s, _, _, n| {
            static_args(n, 0)?;
            s.state.menu_audio_paused.set(true);
            if let Some(h) = s.state.audio.borrow().as_ref() {
                h.system.borrow_mut().pause_sound_and_music();
            }
            Ok(0)
        },
        "resumeSoundAndMusic" => |s, _, _, n| {
            static_args(n, 0)?;
            s.state.menu_audio_paused.set(false);
            if let Some(h) = s.state.audio.borrow().as_ref() {
                h.system.borrow_mut().resume_sound_and_music();
            }
            Ok(0)
        },
        "setShowPausedMessage" => |s, _, cf, n| {
            static_args(n, 1)?;
            let show = super::exposed_methods::bool_arg(cf, 0)?;
            s.state.ui_manager.borrow_mut().show_paused_message = show;
            Ok(0)
        },
        // LuaManager.GlobalObject.instanceItem(String), (ItemKey) (InventoryItem: NOT PORTED)
        "instanceItem" => |s, t, cf, n| {
            static_args(n, 1)?;
            let item_type = super::container_search::type_arg(cf, 0)?.ok_or_else(npe)?;
            let item = super::instance_item::instance_session_item(s, t, &item_type)?;
            ret(cf, item)
        },
        // LuaManager.GlobalObject.setPlayerMouse(nil): the death screen's new character (respawn.rs makes it). A given
        // IsoPlayer (split screen) is NOT PORTED.
        "setPlayerMouse" => |s, _, cf, n| {
            static_args(n, 1)?;
            if !matches!(cf.get(0), Object::Nil) {
                return Err(super::item_place::not_ported(
                    "setPlayerMouse with a player",
                ));
            }
            s.state.character_spawn.borrow_mut().respawn = true;
            Ok(0)
        },
        // LuaManager.GlobalObject.getSpecificPlayer: `IsoPlayer.players[player]` (an index outside the array throws)
        "getSpecificPlayer" => |s, _, cf, n| {
            static_args(n, 1)?;
            let i = int_arg(cf, 0)?;
            let p = usize::try_from(i)
                .ok()
                .and_then(|i| s.state.iso_players.borrow().get(i).cloned())
                .ok_or_else(|| {
                    Fail::Java(crate::se::krka::kahlua::vm::object::Throwable::Java {
                        class: "java.lang.ArrayIndexOutOfBoundsException",
                        message: Some(format!("Index {i} out of bounds for length 4")),
                    })
                })?;
            ret(cf, p.unwrap_or(Object::Nil))
        },
        // LuaManager.GlobalObject.getCell: `IsoWorld.instance.getCell()`, the currentCell
        "getCell" => |s, _, cf, n| {
            static_args(n, 0)?;
            let cell = s.state.iso_cell.borrow().clone();
            ret(cf, cell.unwrap_or(Object::Nil))
        },
        // LuaManager.GlobalObject.getPlayer: `IsoPlayer.getInstance()`
        "getPlayer" => |s, _, cf, n| {
            static_args(n, 0)?;
            let p = s.state.iso_player_instance.borrow().clone();
            ret(cf, p.unwrap_or(Object::Nil))
        },
        // LuaManager.GlobalObject.getPerformance: PerformanceSettings.instance
        "getPerformance" => |s, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, super::exposed_game::performance_settings_instance(s))
        },
        // LuaManager.GlobalObject.getPlayerScreenLeft/Top/Width/Height: IsoCamera.getScreenLeft... of the player, on
        // Core's screen (numPlayers 1: the whole screen for player 0)
        "getPlayerScreenLeft" => |s, _, cf, n| {
            static_args(n, 1)?;
            let p = int_arg(cf, 0)?;
            ret_int(
                cf,
                if p != 1 && p != 3 {
                    0
                } else {
                    core_size(s).0 / 2
                },
            )
        },
        "getPlayerScreenTop" => |s, _, cf, n| {
            static_args(n, 1)?;
            let p = int_arg(cf, 0)?;
            ret_int(
                cf,
                if p != 2 && p != 3 {
                    0
                } else {
                    core_size(s).1 / 2
                },
            )
        },
        "getPlayerScreenWidth" => |s, _, cf, n| {
            static_args(n, 1)?;
            int_arg(cf, 0)?;
            ret_int(cf, core_size(s).0)
        },
        "getPlayerScreenHeight" => |s, _, cf, n| {
            static_args(n, 1)?;
            int_arg(cf, 0)?;
            ret_int(cf, core_size(s).1)
        },
        // LuaManager.GlobalObject.getMouseX / getMouseY: Mouse.getXA / getYA (the live desktop UI keeps its own
        // pointer)
        "getMouseX" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getMouseX") {
                    return f(s, t, cf, n);
                }
            }
            static_args(n, 0)?;
            let x = s.state.mouse.borrow().x;
            ret_int(cf, x)
        },
        "getMouseY" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getMouseY") {
                    return f(s, t, cf, n);
                }
            }
            static_args(n, 0)?;
            let y = s.state.mouse.borrow().y;
            ret_int(cf, y)
        },
        // LuaManager.GlobalObject.getTimestampMs / getTimestamp: System.currentTimeMillis() (/ 1000L), the session's
        // clock (the live desktop UI keeps its own)
        "getTimestampMs" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getTimestampMs") {
                    return f(s, t, cf, n);
                }
            }
            static_args(n, 0)?;
            ret(
                cf,
                Object::Number(s.platform.current_time_millis.get() as f64),
            )
        },
        "getTimestamp" => |s, t, cf, n| {
            if s.state.ui_runtime.borrow().viewport.is_some() {
                if let Some(f) = super::ui_runtime::global_method("getTimestamp") {
                    return f(s, t, cf, n);
                }
            }
            static_args(n, 0)?;
            ret(
                cf,
                Object::Number((s.platform.current_time_millis.get() / 1000) as f64),
            )
        },
        // LuaManager.GlobalObject.getNumActivePlayers: `IsoPlayer.numPlayers`, 1 from its initialiser; the single
        // player paths the session runs (IsoWorld.init) only set it to 1 again
        "getNumActivePlayers" => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_int(cf, 1)
        },
        // FMODSoundBank.instance (BaseSoundBank.instance): made by GameWindow.mainThreadInit (an FMODSoundBank, a
        // DummySoundBank with sound disabled, as in the `-nosound` client whose startup ran); null in a state
        // without that startup.
        // LuaManager.GlobalObject.getSoundManager: SoundManager.instance
        "getSoundManager" => |s, t, cf, n| {
            static_args(n, 0)?;
            let o = super::exposed_game::sound_manager(s);
            if o.is_nil() && s.state.ui_runtime.borrow().viewport.is_some() {
                // the live desktop UI (upstream's ui_runtime, a viewport set): its stand-in sound manager
                if let Some(f) = super::ui_runtime::global_method("getSoundManager") {
                    return f(s, t, cf, n);
                }
            }
            if o.is_nil() {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: zombie.Lua.LuaManager$GlobalObject.getSoundManager without a client's startup",
                )));
            }
            ret(cf, o)
        },
        // LuaManager.GlobalObject.ZombRand(double max): 0 for 0, `-RandLua.Next(-(long)max)` below 0, else
        // `RandLua.Next((long)max)`; ZombRand(double min, double max): `RandLua.Next((int)min, (int)max)`.
        "ZombRand" => |s, _, cf, n| {
            let client = s.state.client.borrow().clone();
            let Some(client) = client else {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: ZombRand without a client's startup",
                )));
            };
            let mut rand = client.rand_lua.borrow_mut();
            let num = |i: i32| match cf.get(i) {
                Object::Number(d) => Ok(d),
                o => Err(type_error("double", &o)),
            };
            let v = match n {
                1 => {
                    let max = num(0)?;
                    if max == 0.0 {
                        0.0
                    } else if max < 0.0 {
                        -(rand.next_long((max as i64).wrapping_neg()) as f64)
                    } else {
                        rand.next_long(max as i64) as f64
                    }
                }
                2 => {
                    let (min, max) = (num(0)?, num(1)?);
                    rand.next_range(min as i32, max as i32) as f64
                }
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: ZombRand with these arguments",
                    )))
                }
            };
            drop(rand);
            ret(cf, Object::Number(v))
        },
        // ZombRandFloat: RandLua.INSTANCE.Next(float, float)
        "ZombRandFloat" => |s, _, cf, n| {
            static_args(n, 2)?;
            let (min, max) = (
                super::exposed_methods::float_arg(cf, 0)?,
                super::exposed_methods::float_arg(cf, 1)?,
            );
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let v = client.rand_lua.borrow_mut().next_float(min, max);
            super::exposed_methods::ret_float(cf, v)
        },
        // getAllVoiceStyles: a copy of VoiceStyles.instance.styles sorted by the translated `IGUI_Voice_<name>`
        // (String.compareTo; the unnamed style first), without the unnamed ones; empty when the instance is null.
        // The elements are the instance's VoiceStyle objects (one Lua value each).
        "getAllVoiceStyles" => |s, _, cf, n| {
            static_args(n, 0)?;
            let client = s.state.client.borrow().clone();
            let mut out = Vec::new();
            if let Some(styles) = client
                .as_ref()
                .and_then(|c| c.shared.get())
                .and_then(|sh| sh.voice_styles.as_ref())
            {
                let mut err = None;
                let order = styles.all_sorted(|a, b| {
                    let t = |v: &crate::zombie::core::skinnedmodel::population::voice_styles::VoiceStyle| {
                        translator_get_text(s, &format!("IGUI_Voice_{}", v.name), &[])
                    };
                    match (t(a), t(b)) {
                        (Ok(x), Ok(y)) => x.encode_utf16().cmp(y.encode_utf16()),
                        (Err(e), _) | (_, Err(e)) => {
                            err.get_or_insert(e);
                            std::cmp::Ordering::Equal
                        }
                    }
                });
                if let Some(e) = err {
                    return Err(e);
                }
                for i in order {
                    out.push(voice_style_object(s, i, &styles.styles[i]));
                }
            }
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(out)))))
        },
        "getFMODSoundBank" | "getBaseSoundBank" => |s, _, cf, n| {
            static_args(n, 0)?;
            ret(cf, super::exposed_game::base_sound_bank(s))
        },
        // InventoryItemFactory.getItem(itemType, true). NOT PORTED: the "...Empty" name of a fluid container
        "getItem" => |s, _, cf, n| {
            static_args(n, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            let client = s.state.client.borrow().clone();
            let item = client.and_then(|c| {
                c.find_item(&name)
                    .map(|i| super::exposed_game::item_object(s, i))
            });
            ret(cf, item.unwrap_or(Object::Nil))
        },
        "getScriptManager" => |s, _, cf, n| {
            static_args(n, 0)?;
            ret(
                cf,
                singleton(s, class_named("zombie.scripting.ScriptManager")),
            )
        },
        "instanceof" => |_, _, cf, n| {
            static_args(n, 2)?;
            let name = string_arg(cf, 1)?;
            let o = cf.get(0);
            if o.is_nil() {
                return ret_bool(cf, false);
            }
            let name = name.ok_or_else(npe)?;
            ret_bool(cf, instance_of_name(&o, &name))
        },
        // LuaManager.GlobalObject.typeof: a userdata's getClassSimpleName, a table's `Type` field when it is a
        // string, else KahluaUtil.type.
        "typeof" => |_, _, cf, n| {
            static_args(n, 1)?;
            let o = cf.get(0);
            match &o {
                Object::Userdata(u) => ret_str(cf, Some(class_simple_name(u.class()))),
                Object::Table(t) => match KahluaTableImpl::rawget(t, &Object::str("Type"))? {
                    ty @ Object::String(_) => ret(cf, ty),
                    _ => ret_str(cf, Some(type_name(&o))),
                },
                _ => ret_str(cf, Some(type_name(&o))),
            }
        },
        // null unless Core.debug and DebugType.ISUIStackTrace are on (the stack trace text is not ported).
        "getISUIStackTrace" => |s, _, cf, n| {
            static_args(n, 1)?;
            match cf.get(0) {
                Object::Number(_) => {}
                o => return Err(type_error("int", &o)),
            }
            if s.debug {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: LuaManager$GlobalObject.getISUIStackTrace with Core.debug",
                )));
            }
            ret(cf, Object::Nil)
        },
        _ => return None,
    })
}

/// zombie.characters.SurvivorFactory: the lists Lua registers for randomName.
pub(super) fn survivor_factory(s: &Rc<JavaStatics>) -> SurvivorFactory {
    let names = |field: &str| -> Vec<String> {
        match s.field("zombie.characters.SurvivorFactory", field) {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<ArrayListObject>()
                .map(|l| l.0.borrow().iter().map(Object::java_to_string).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    SurvivorFactory {
        female_forenames: names("FemaleForenames"),
        male_forenames: names("MaleForenames"),
        surnames: names("Surnames"),
    }
}

/// Decode an exposed ResourceLocation value, including those returned by ResourceLocation.of.
pub(super) fn resource_location_id(cf: &FrameRef, i: i32) -> Result<String, Fail> {
    const CLASS: &str = "zombie.scripting.objects.ResourceLocation";
    match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<MenuLocationObject>()
            .filter(|o| o.class_name == CLASS)
            .map(|o| o.id.clone())
            .or_else(|| {
                u.as_any()
                    .downcast_ref::<JavaObject>()
                    .filter(|o| o.class.name == CLASS)
                    .map(|o| o.id.to_owned())
            })
            .ok_or_else(npe),
        Object::Nil => Err(npe()),
        o => Err(type_error("ResourceLocation", &o)),
    }
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.GameSounds.fix3DListenerPosition: nothing with `Core.soundDisabled`
        ("zombie.GameSounds", "fix3DListenerPosition") => |s, _, cf, n| {
            static_args(n, 1)?;
            let in_menu = super::exposed_methods::bool_arg(cf, 0)?;
            if let Some(h) = s.state.audio.borrow().as_ref() {
                h.system.borrow_mut().fix_3d_listener_position(in_menu);
            }
            Ok(0)
        },
        // IsoPlayer.getPlayers: `new ArrayList<>(Arrays.asList(players))`, the four slots (null where no player)
        ("zombie.characters.IsoPlayer", "getPlayers") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let players: Vec<Object> = s
                .state
                .iso_players
                .borrow()
                .iter()
                .map(|p| p.clone().unwrap_or(Object::Nil))
                .collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(players)))))
        },
        // IsoPlayer.allPlayersDead. The port adds no co-op player later (`IsoWorld.addCoopPlayers` is empty).
        ("zombie.characters.IsoPlayer", "allPlayersDead") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let alive = s.state.iso_players.borrow().iter().flatten().any(|p| {
                matches!(p, Object::Userdata(u) if u
                    .as_any()
                    .downcast_ref::<super::exposed_player::IsoPlayerObject>()
                    .is_some_and(|p| !super::ingame_time::is_dead(p)))
            });
            ret_bool(cf, !alive)
        },
        ("zombie.scripting.objects.ResourceLocation", "of") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let id = string_arg(cf, 0)?.ok_or_else(npe)?;
            let loc = ResourceLocation::of(&id).map_err(Throwable::runtime)?;
            ret(
                cf,
                ud(Rc::new(MenuLocationObject {
                    class_name: "zombie.scripting.objects.ResourceLocation",
                    id: loc.to_string(),
                })),
            )
        },
        ("zombie.scripting.objects.ItemBodyLocation", "get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = resource_location_id(cf, 0)?;
            let location = ResourceLocation::of(&id).map_err(Throwable::runtime)?;
            ret(cf, body_location_object(s, &location))
        },
        ("zombie.scripting.objects.CharacterTrait", "get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = resource_location_id(cf, 0)?;
            let location = ResourceLocation::of(&id).map_err(Throwable::runtime)?;
            ret(
                cf,
                registry_object(s, "zombie.scripting.objects.CharacterTrait", &location),
            )
        },
        ("zombie.scripting.objects.ItemTag", "get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = resource_location_id(cf, 0)?;
            let location = ResourceLocation::of(&id).map_err(Throwable::runtime)?;
            ret(
                cf,
                registry_object(s, "zombie.scripting.objects.ItemTag", &location),
            )
        },
        // Core.getTileScale: the static `tileScale`, which GameWindow.enter sets to `getOptionTexture2x() ? 2 : 1`;
        // its port (zombie::game_window::ClientStartup::enter) loads the 2x packs, so 2 (the initialiser too)
        ("zombie.core.Core", "getTileScale") => |_, _, cf, n| {
            static_args(n, 0)?;
            ret_int(cf, 2)
        },
        // zombie.core.ImmutableColor(float, float, float[, float]): used by the menu's color pickers.
        ("zombie.core.ImmutableColor", "new") => |_, _, cf, n| {
            let color = match n {
                3 => {
                    ImmutableColor::new_rgb(float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?)
                }
                4 => ImmutableColor::new(
                    float_arg(cf, 0)?,
                    float_arg(cf, 1)?,
                    float_arg(cf, 2)?,
                    float_arg(cf, 3)?,
                ),
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: ImmutableColor.new with these arguments",
                    )))
                }
            };
            ret(cf, ud(Rc::new(ImmutableColorObject(color))))
        },
        // Color(float, float, float, float) (MultiLuaJavaInvoker tries the float constructor before the all-int one
        // for Lua numbers): the channels clamped to [0, 1]; Color(float, float, float): not clamped, alpha 1
        ("zombie.core.Color", "new") => |_, _, cf, n| {
            let c = match n {
                4 => Color::new_clamped(
                    float_arg(cf, 0)?,
                    float_arg(cf, 1)?,
                    float_arg(cf, 2)?,
                    float_arg(cf, 3)?,
                ),
                3 => Color {
                    r: float_arg(cf, 0)?,
                    g: float_arg(cf, 1)?,
                    b: float_arg(cf, 2)?,
                    a: 1.0,
                },
                0 => Color::default(),
                _ => return Err(arg_count_error(4, n)),
            };
            ret(cf, ud(Rc::new(ColorObject(RefCell::new(c)))))
        },
        // PZMath.clamp: of its four overloads (float, int, long, double) MultiLuaJavaInvoker takes the first in its
        // invoker list whose primitives a Double fits (the int one is sorted last); that list follows getMethods(),
        // whose order of same-named overloads depends on the JVM run. Measured in luagame's state (the client after
        // its startup): the double one (clamp(431.8125, 0, 396.00000000000006) gives 396.00000000000006); a
        // standalone exposer of PZMath alone reached the float one instead.
        ("zombie.core.math.PZMath", "clamp") => |_, _, cf, n| {
            static_args(n, 3)?;
            let num = |i| match cf.get(i) {
                Object::Number(d) => Ok(d),
                o => Err(type_error("double", &o)),
            };
            let (val, min, max) = (num(0)?, num(1)?, num(2)?);
            let v = if val < min {
                min
            } else if val > max {
                max
            } else {
                val
            };
            ret(cf, Object::Number(v))
        },
        // zombie.core.math.PZMath.clamp_01: `clamp(val, 0.0F, 1.0F)`, the float overload (its only one)
        ("zombie.core.math.PZMath", "clamp_01") => |_, _, cf, n| {
            static_args(n, 1)?;
            // f32::clamp is the same comparisons in the same order (a NaN value stays NaN)
            ret_float(cf, float_arg(cf, 0)?.clamp(0.0, 1.0))
        },
        // zombie.core.math.PZMath.clampFloat(float, float, float): `clamp(val, min, max)` (the float one)
        ("zombie.core.math.PZMath", "clampFloat") => |_, _, cf, n| {
            static_args(n, 3)?;
            let (v, lo, hi) = (float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?);
            ret_float(cf, crate::zombie::core::math::pz_math::clamp(v, lo, hi))
        },
        // zombie.core.math.PZMath.lerp: with three numbers only lerp(float, float, float) fits (the other
        // overloads take a LerpType or vectors)
        ("zombie.core.math.PZMath", "lerp") => |_, _, cf, n| {
            static_args(n, 3)?;
            let (a, b, t) = (float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?);
            ret_float(cf, crate::zombie::core::math::pz_math::lerp(a, b, t))
        },
        // zombie.core.math.PZMath.radToDeg(float)
        ("zombie.core.math.PZMath", "radToDeg") => |_, _, cf, n| {
            static_args(n, 1)?;
            ret_float(
                cf,
                crate::zombie::core::math::pz_math::rad_to_deg(float_arg(cf, 0)?),
            )
        },
        // zombie.core.math.PZMath.ceil(float), its only overload
        ("zombie.core.math.PZMath", "ceil") => |_, _, cf, n| {
            static_args(n, 1)?;
            ret_float(
                cf,
                crate::zombie::core::math::pz_math::ceil(float_arg(cf, 0)?),
            )
        },
        // zombie.core.math.PZMath.min / max with 2 to 5 numbers: the float overload of that arity (the int ones
        // are sorted after it, as for `clamp` above), folded from the right as the Java does
        ("zombie.core.math.PZMath", "min") => {
            |_, _, cf, n| pz_min_max(cf, n, crate::zombie::core::math::pz_math::min)
        }
        ("zombie.core.math.PZMath", "max") => {
            |_, _, cf, n| pz_min_max(cf, n, crate::zombie::core::math::pz_math::max)
        }
        ("zombie.characters.traits.ObservationFactory", "addObservation") => |s, _, cf, n| {
            static_args(n, 3)?;
            let (ty, name, desc) = (string_arg(cf, 0)?, string_arg(cf, 1)?, string_arg(cf, 2)?);
            let u = observations(s)?;
            if let Some(m) = u.as_any().downcast_ref::<ObservationMapObject>() {
                m.0.borrow_mut()
                    .add_observation(ty.as_deref(), name.as_deref(), desc.as_deref());
            }
            Ok(0)
        },
        ("zombie.characters.traits.ObservationFactory", "setMutualExclusive") => |s, _, cf, n| {
            static_args(n, 2)?;
            let (a, b) = (string_arg(cf, 0)?, string_arg(cf, 1)?);
            let u = observations(s)?;
            if let Some(m) = u.as_any().downcast_ref::<ObservationMapObject>() {
                m.0.borrow_mut()
                    .set_mutual_exclusive(a.as_deref(), b.as_deref())?;
            }
            Ok(0)
        },
        // SurvivorFactory.addSurname / addFemaleForename / addMaleForename:
        // `<list>.add(Translator.getText("SurvivorSurname_" / "SurvivorName_" + name))` (no translation file is
        // loaded in this state, so the text is the key).
        ("zombie.characters.SurvivorFactory", "addSurname") => {
            |s, _, cf, n| survivor_name(s, cf, n, "SurvivorSurname_", "Surnames")
        }
        ("zombie.characters.SurvivorFactory", "addFemaleForename") => {
            |s, _, cf, n| survivor_name(s, cf, n, "SurvivorName_", "FemaleForenames")
        }
        ("zombie.characters.SurvivorFactory", "addMaleForename") => {
            |s, _, cf, n| survivor_name(s, cf, n, "SurvivorName_", "MaleForenames")
        }
        // SurvivorFactory.CreateSurvivor(): over the static name lists, drawing from Rand (the startup's
        // RandStandard). The registries the descriptor is put in (IsoWorld.survivorDescriptors,
        // IsoGameCharacter.getSurvivorMap) are not modelled.
        // zombie.characters.SurvivorFactory.randomName: assign names from the descriptor's current body type.
        ("zombie.characters.SurvivorFactory", "randomName") => |s, _, cf, n| {
            static_args(n, 1)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let value = cf.get(0);
            let Object::Userdata(desc) = &value else {
                return Err(type_error("SurvivorDesc", &value));
            };
            let desc = desc
                .as_any()
                .downcast_ref::<SurvivorDescObject>()
                .ok_or_else(|| type_error("SurvivorDesc", &value))?;
            survivor_factory(s)
                .random_name(
                    &mut desc.0.borrow_mut(),
                    &mut client.rand_standard.borrow_mut(),
                )
                .map_err(Throwable::runtime)?;
            Ok(0)
        },
        ("zombie.characters.SurvivorFactory", "CreateSurvivor") => |s, _, cf, n| {
            let client = s.state.client.borrow().clone();
            use crate::zombie::characters::survivor_factory::SurvivorType;
            let client = client.ok_or_else(npe)?;
            let factory = survivor_factory(s);
            let mut id_count = s.state.survivor_desc_id_count.get();
            let mut rand = client.rand_standard.borrow_mut();
            let desc = if n == 0 {
                factory.create_survivor(&mut rand, &mut id_count)
            } else {
                let arg = cf.get(0);
                let kind = match &arg {
                    Object::Userdata(u) => u.as_any().downcast_ref::<super::exposer::JavaEnum>(),
                    _ => None,
                };
                let kind = match kind
                    .filter(|v| v.class.name == "zombie.characters.SurvivorFactory$SurvivorType")
                    .map(|v| v.name)
                {
                    Some("Friendly") => SurvivorType::Friendly,
                    Some("Neutral") => SurvivorType::Neutral,
                    Some("Aggressive") => SurvivorType::Aggressive,
                    _ => return Err(type_error("SurvivorType", &arg)),
                };
                if n == 1 {
                    factory.create_survivor_of_type(kind, &mut rand, &mut id_count)
                } else {
                    want_args(n, false, 2)?;
                    let female = super::exposed_methods::bool_arg(cf, 1)?;
                    factory.create_survivor_with_gender(kind, female, &mut rand, &mut id_count)
                }
            };
            drop(rand);
            // the descriptor took its id before randomName can fail
            s.state.survivor_desc_id_count.set(id_count);
            let desc = desc.map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            ret(
                cf,
                ud(Rc::new(SurvivorDescObject(
                    RefCell::new(desc),
                    Rc::new(super::exposed_inventory_item::WornItemsObject::Descriptor(
                        Rc::new(RefCell::new(Vec::new())),
                    )),
                ))),
            )
        },
        // IsoSurvivor(SurvivorDesc, IsoCell, int, int, int) with a null cell (zombie::characters::iso_survivor): the
        // descriptor's instance is this survivor, then OnCreateSurvivor (this) and OnCreateLivingCharacter (this,
        // descriptor) run their callbacks protected, then initWornItems/initAttachedItems("Human"). The (IsoCell) and
        // (..., boolean) overloads and a world cell are not ported.
        ("zombie.characters.IsoSurvivor", "new") => |s, thread, cf, n| {
            let client = s.state.client.borrow().clone();
            let (Some(client), 5, Object::Nil) = (client, n, cf.get(1)) else {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: IsoSurvivor.new with these arguments or without a client's startup",
                )));
            };
            let desc = match cf.get(0) {
                Object::Userdata(u) if u.as_any().is::<SurvivorDescObject>() => u,
                Object::Nil => return Err(npe()),
                o => return Err(type_error("SurvivorDesc", &o)),
            };
            let (x, y, z) = (int_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?);
            let torso = {
                let d = desc
                    .as_any()
                    .downcast_ref::<SurvivorDescObject>()
                    .ok_or_else(npe)?;
                let t = d.0.borrow().torso.clone();
                t
            };
            let survivor = IsoSurvivor::new(
                &client,
                &mut client.rand_standard.borrow_mut(),
                &mut s.state.outfit_rng.borrow_mut(),
                &mut s.state.character_ids.borrow_mut(),
                &torso,
                x,
                y,
                z,
            )
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            let inventory = Rc::new(ItemContainerObject {
                inventory: survivor.inventory.clone(),
                parent_id: survivor.id,
            });
            let me = Rc::new(IsoSurvivorObject {
                survivor: RefCell::new(survivor),
                descriptor: desc.clone(),
                inventory,
            });
            let env = s.env()?;
            s.events
                .trigger_event("OnCreateSurvivor", &env, thread, &[ud(me.clone())])?;
            s.events.trigger_event(
                "OnCreateLivingCharacter",
                &env,
                thread,
                &[ud(me.clone()), Object::Userdata(desc)],
            )?;
            let worn = s.state.body_locations.borrow_mut().get_group("Human")?;
            let attached = s.state.attached_locations.borrow_mut().get_group("Human")?;
            me.survivor
                .borrow_mut()
                .after_events(&worn.id, &attached.id);
            ret(cf, ud(me))
        },
        // SurvivorDesc.addTrouserColor: `TrouserCommonColors.add(color.toColor())`.
        ("zombie.characters.SurvivorDesc", "addTrouserColor") => |s, _, cf, n| {
            static_args(n, 1)?;
            let u = color_info_arg(cf, 0)?.ok_or_else(npe)?;
            let c = u
                .as_any()
                .downcast_ref::<ColorInfo>()
                .ok_or_else(npe)?
                .to_color();
            let o = ud(Rc::new(ColorObject(RefCell::new(c))));
            add_to_static_list(
                s,
                "zombie.characters.SurvivorDesc",
                "TrouserCommonColors",
                o,
            )
        },
        // SurvivorDesc.addHairColor: `HairCommonColors.add(color.toImmutableColor())`.
        ("zombie.characters.SurvivorDesc", "addHairColor") => |s, _, cf, n| {
            static_args(n, 1)?;
            let u = color_info_arg(cf, 0)?.ok_or_else(npe)?;
            let c = u
                .as_any()
                .downcast_ref::<ColorInfo>()
                .ok_or_else(npe)?
                .to_immutable_color();
            let o = ud(Rc::new(ImmutableColorObject(c)));
            add_to_static_list(s, "zombie.characters.SurvivorDesc", "HairCommonColors", o)
        },
        // PerkFactory.getPerkName: `type.getName()`. A Perk's name is its id until PerkFactory.init translates
        // it (GameWindow.initShared, run only in a client's startup).
        ("zombie.characters.skills.PerkFactory", "getPerkName") => |s, _, cf, n| {
            static_args(n, 1)?;
            let u = registry_arg(cf, 0, "zombie.characters.skills.PerkFactory$Perk", "Perk")?
                .ok_or_else(npe)?;
            let id = u
                .as_any()
                .downcast_ref::<JavaObject>()
                .map(|o| o.id)
                .ok_or_else(npe)?;
            let client = s.state.client.borrow().clone();
            let name = match client.as_ref().and_then(|c| c.shared.get()) {
                Some(shared) => shared.perks.get_name(id).to_string(),
                None => id.to_string(),
            };
            ret(cf, Object::str(&name))
        },
        _ => return None,
    })
}

/// Runs `f` on a SurvivorDesc receiver: a descriptor of its own, or a character's `descriptor`
/// (exposed_character::PartObject).
pub(super) fn with_desc<T>(
    cf: &FrameRef,
    f: impl FnOnce(&mut SurvivorDesc) -> T,
) -> Result<T, Fail> {
    if let Object::Userdata(u) = cf.get(0) {
        if let Some(d) = u.as_any().downcast_ref::<SurvivorDescObject>() {
            return Ok(f(&mut d.0.borrow_mut()));
        }
        if let Some(r) = super::exposed_character::with_descriptor(&u, f) {
            return r;
        }
    }
    // the receiver check's own error (a receiver of another type)
    Err(super::exposed_methods::this::<SurvivorDescObject>(cf)
        .err()
        .unwrap_or_else(npe))
}

/// A SurvivorDesc setter's String argument. The port's fields are not nullable: null is not ported.
fn desc_string_arg(cf: &FrameRef) -> Result<String, Fail> {
    string_arg(cf, 1)?.ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: a null String in a SurvivorDesc field",
        ))
    })
}

/// An ImmutableColor getter of no argument returning a number.
fn imm_color(cf: &FrameRef, n: i32, f: impl FnOnce(&ImmutableColor) -> f64) -> Ret {
    want_args(n, true, 0)?;
    with_this!(
        cf,
        ImmutableColorObject,
        c,
        ret(cf, Object::Number(f(&c.0)))
    )
}

/// zombie.core.skinnedmodel.population.VoiceStyle as a Lua value: VoiceStyles.instance's style at `index`.
pub struct VoiceStyleObject {
    pub index: usize,
    pub style: crate::zombie::core::skinnedmodel::population::voice_styles::VoiceStyle,
}

impl Userdata for VoiceStyleObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.skinnedmodel.population.VoiceStyle")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.core.skinnedmodel.population.VoiceStyle@{:x}",
            hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua value of VoiceStyles.instance's style `index` (the same one each time).
fn voice_style_object(
    s: &Rc<JavaStatics>,
    index: usize,
    style: &crate::zombie::core::skinnedmodel::population::voice_styles::VoiceStyle,
) -> Object {
    let mut m = s.state.voice_style_objects.borrow_mut();
    let o = m
        .entry(index)
        .or_insert_with(|| {
            Rc::new(VoiceStyleObject {
                index,
                style: style.clone(),
            })
        })
        .clone();
    ud(o)
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.inventory.types.Clothing", "getFullType") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(
                cf,
                Some(
                    &this::<MenuClothingItemObject>(cf)?
                        .as_any()
                        .downcast_ref::<MenuClothingItemObject>()
                        .ok_or_else(npe)?
                        .full_type,
                ),
            )
        },
        // zombie.inventory.types.Clothing.getName: a newly created menu garment has no status prefix.
        ("zombie.inventory.types.Clothing", "getDisplayName" | "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(
                cf,
                Some(
                    &this::<MenuClothingItemObject>(cf)?
                        .as_any()
                        .downcast_ref::<MenuClothingItemObject>()
                        .ok_or_else(npe)?
                        .display_name,
                ),
            )
        },
        // InventoryItem.getTexture of a new garment (no mod data)
        ("zombie.inventory.types.Clothing", "getTexture" | "getTex") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuClothingItemObject>(cf)?;
            let item = item.as_any().downcast_ref::<MenuClothingItemObject>();
            let texture = item.ok_or_else(npe)?.texture.as_ref();
            ret(cf, super::instance_item::texture_value(s, texture))
        },
        ("zombie.inventory.types.Clothing", "IsClothing") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            this::<MenuClothingItemObject>(cf)?;
            ret_bool(cf, true)
        },
        ("zombie.inventory.types.Clothing", "getBodyLocation") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuClothingItemObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuClothingItemObject>()
                .ok_or_else(npe)?;
            let location = ResourceLocation::of(&item.body_location)
                .map_err(Throwable::runtime)?
                .path;
            ret(
                cf,
                ud(Rc::new(MenuLocationObject {
                    class_name: "zombie.scripting.objects.ItemBodyLocation",
                    id: location,
                })),
            )
        },
        ("zombie.inventory.types.Clothing", "getVisual") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuClothingItemObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuClothingItemObject>()
                .ok_or_else(npe)?;
            ret(
                cf,
                ud(Rc::new(MenuItemVisualObject {
                    visual: Rc::clone(&item.visual),
                    asset: item.asset.clone(),
                })),
            )
        },
        ("zombie.inventory.types.Clothing", "getClothingItem") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuClothingItemObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuClothingItemObject>()
                .ok_or_else(npe)?;
            ret(
                cf,
                item.asset.clone().map_or(Object::Nil, |asset| {
                    ud(Rc::new(MenuClothingAssetObject(asset)))
                }),
            )
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "getClothingItem") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            ret(
                cf,
                item.asset.clone().map_or(Object::Nil, |asset| {
                    ud(Rc::new(MenuClothingAssetObject(asset)))
                }),
            )
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "getBaseTexture") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            let value = item.visual.borrow().base_texture;
            ret_int(cf, value)
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "getTextureChoice") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            let value = item.visual.borrow().texture_choice;
            ret_int(cf, value)
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "setBaseTexture") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let value = int_arg(cf, 1)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            item.visual.borrow_mut().base_texture = value;
            Ok(0)
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "setTextureChoice") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let value = int_arg(cf, 1)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            item.visual.borrow_mut().texture_choice = value;
            Ok(0)
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "getTint") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            let tint = item.visual.borrow().tint.unwrap_or([255; 3]);
            ret(
                cf,
                ud(Rc::new(ImmutableColorObject(ImmutableColor {
                    r: tint[0] as f32 / 255.0,
                    g: tint[1] as f32 / 255.0,
                    b: tint[2] as f32 / 255.0,
                    a: 1.0,
                }))),
            )
        },
        ("zombie.core.skinnedmodel.visual.ItemVisual", "setTint") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            let color = u
                .as_any()
                .downcast_ref::<ImmutableColorObject>()
                .ok_or_else(npe)?
                .0;
            let item = this::<MenuItemVisualObject>(cf)?;
            let item = item
                .as_any()
                .downcast_ref::<MenuItemVisualObject>()
                .ok_or_else(npe)?;
            item.visual.borrow_mut().tint = Some([
                (color.r * 255.0) as i32,
                (color.g * 255.0) as i32,
                (color.b * 255.0) as i32,
            ]);
            Ok(0)
        },
        ("zombie.core.skinnedmodel.population.ClothingItem", "getAllowRandomTint") => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let a = this::<MenuClothingAssetObject>(cf)?;
                ret_bool(
                    cf,
                    a.as_any()
                        .downcast_ref::<MenuClothingAssetObject>()
                        .ok_or_else(npe)?
                        .0
                        .allow_random_tint,
                )
            }
        }
        ("zombie.core.skinnedmodel.population.ClothingItem", "hasModel") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let a = this::<MenuClothingAssetObject>(cf)?;
            let a = &a
                .as_any()
                .downcast_ref::<MenuClothingAssetObject>()
                .ok_or_else(npe)?
                .0;
            ret_bool(cf, a.has_model())
        },
        ("zombie.core.skinnedmodel.population.ClothingItem", "getBaseTextures") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            clothing_asset_textures(cf, false)
        },
        ("zombie.core.skinnedmodel.population.ClothingItem", "getTextureChoices") => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                clothing_asset_textures(cf, true)
            }
        }
        ("zombie.core.skinnedmodel.population.ClothingItem", "getDecalGroup") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let a = this::<MenuClothingAssetObject>(cf)?;
            let decal = a
                .as_any()
                .downcast_ref::<MenuClothingAssetObject>()
                .ok_or_else(npe)?
                .0
                .decal_group
                .clone();
            ret_str(cf, decal.as_deref())
        },
        ("zombie.scripting.objects.ResourceLocation", "toString") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = this::<MenuLocationObject>(cf)?
                .as_any()
                .downcast_ref::<MenuLocationObject>()
                .ok_or_else(npe)?
                .id
                .clone();
            ret_str(cf, Some(&id))
        },
        ("zombie.scripting.objects.ItemBodyLocation", "getTranslationName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = this::<MenuLocationObject>(cf)?
                .as_any()
                .downcast_ref::<MenuLocationObject>()
                .ok_or_else(npe)?
                .id
                .clone();
            ret_str(cf, Some(&id))
        },
        // ---- ImmutableColor's getters: the floats, and `(int)(x * 255.0F)` ----
        ("zombie.core.ImmutableColor", "getRedFloat") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from(c.r))
        }
        ("zombie.core.ImmutableColor", "getGreenFloat") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from(c.g))
        }
        ("zombie.core.ImmutableColor", "getBlueFloat") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from(c.b))
        }
        ("zombie.core.ImmutableColor", "getAlphaFloat") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from(c.a))
        }
        ("zombie.core.ImmutableColor", "getRedInt") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from((c.r * 255.0) as i32))
        }
        ("zombie.core.ImmutableColor", "getGreenInt") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from((c.g * 255.0) as i32))
        }
        ("zombie.core.ImmutableColor", "getBlueInt") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from((c.b * 255.0) as i32))
        }
        ("zombie.core.ImmutableColor", "getAlphaInt") => {
            |_, _, cf, n| imm_color(cf, n, |c| f64::from((c.a * 255.0) as i32))
        }
        // ---- VoiceStyle's getters ----
        ("zombie.core.skinnedmodel.population.VoiceStyle", "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, VoiceStyleObject, v, ret_str(cf, Some(&v.style.name)))
        },
        ("zombie.core.skinnedmodel.population.VoiceStyle", "getPrefix") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, VoiceStyleObject, v, ret_str(cf, Some(&v.style.prefix)))
        },
        ("zombie.core.skinnedmodel.population.VoiceStyle", "getVoiceType") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, VoiceStyleObject, v, ret_int(cf, v.style.voice_type))
        },
        ("zombie.core.skinnedmodel.population.VoiceStyle", "getBodyTypeDefault") => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(
                    cf,
                    VoiceStyleObject,
                    v,
                    ret_int(cf, v.style.body_type_default)
                )
            }
        }
        // isValid: a prefix that is not null or whitespace
        ("zombie.core.skinnedmodel.population.VoiceStyle", "isValid") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                VoiceStyleObject,
                v,
                ret_bool(
                    cf,
                    !crate::zombie::util::string_utils::is_null_or_whitespace(Some(
                        &v.style.prefix
                    ))
                )
            )
        },
        // ---- SurvivorDesc's field getters and setters ----
        ("zombie.characters.SurvivorDesc", "getHumanVisual") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let me = this::<SurvivorDescObject>(cf)?;
            ret(cf, super::exposed_creation::human_visual_object(s, &me))
        },
        // SurvivorDesc.getWornItems: its final WornItems field; this main-menu descriptor begins with no outfit.
        ("zombie.characters.SurvivorDesc", "getWornItems") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let me = this::<SurvivorDescObject>(cf)?;
            let d = me
                .as_any()
                .downcast_ref::<SurvivorDescObject>()
                .ok_or_else(npe)?;
            ret(cf, ud(d.1.clone()))
        },
        // getCommonHairColor: the static list HairCommonColors itself
        ("zombie.characters.SurvivorDesc", "getCommonHairColor") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_desc(cf, |_| ())?;
            ret(
                cf,
                s.field("zombie.characters.SurvivorDesc", "HairCommonColors"),
            )
        },
        ("zombie.characters.SurvivorDesc", "getForename") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.forename.clone())?;
            ret_str(cf, Some(&v))
        },
        ("zombie.characters.SurvivorDesc", "setForename") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = desc_string_arg(cf)?;
            with_desc(cf, |d| d.forename = v)?;
            Ok(0)
        },
        ("zombie.characters.SurvivorDesc", "getSurname") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.surname.clone())?;
            ret_str(cf, Some(&v))
        },
        ("zombie.characters.SurvivorDesc", "setSurname") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = desc_string_arg(cf)?;
            with_desc(cf, |d| d.surname = v)?;
            Ok(0)
        },
        // getFullname: `forename + " " + surname`
        ("zombie.characters.SurvivorDesc", "getFullname") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| format!("{} {}", d.forename, d.surname))?;
            ret_str(cf, Some(&v))
        },
        ("zombie.characters.SurvivorDesc", "getTorso") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.torso.clone())?;
            ret_str(cf, Some(&v))
        },
        // SurvivorDesc.setWornItem: `wornItems.setItem(location, item)` (WornItems.setItem, see worn_set_item)
        ("zombie.characters.SurvivorDesc", "setWornItem") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let desc = this::<SurvivorDescObject>(cf)?;
            let desc = desc
                .as_any()
                .downcast_ref::<SurvivorDescObject>()
                .ok_or_else(npe)?;
            let location = body_location_arg(cf, 1)?;
            let items = match &*desc.1 {
                super::exposed_inventory_item::WornItemsObject::Descriptor(items) => {
                    Rc::clone(items)
                }
                _ => return Err(npe()),
            };
            let item = match cf.get(2) {
                Object::Nil => None,
                Object::Userdata(u) => {
                    let item = u
                        .as_any()
                        .downcast_ref::<MenuClothingItemObject>()
                        .ok_or_else(|| type_error("InventoryItem", &Object::Userdata(u.clone())))?;
                    Some((
                        item.full_type.clone(),
                        item.body_location.clone(),
                        item.display_name.clone(),
                        item.asset.clone(),
                        Rc::clone(&item.visual),
                        item.texture.clone(),
                    ))
                }
                o => return Err(type_error("InventoryItem", &o)),
            };
            let group = s.state.body_locations.borrow_mut().get_group("Human")?;
            let item = item.map(
                |(full_type, body_location, display_name, asset, visual, texture)| {
                    Rc::new(MenuClothingItemObject {
                        full_type,
                        body_location,
                        display_name,
                        asset,
                        visual,
                        texture,
                    })
                },
            );
            worn_set_item(&group, &mut items.borrow_mut(), location, item, |a, b| {
                Rc::ptr_eq(&a.visual, &b.visual)
            })?;
            Ok(0)
        },
        ("zombie.characters.SurvivorDesc", "getWornItem") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let desc = this::<SurvivorDescObject>(cf)?;
            let desc = desc
                .as_any()
                .downcast_ref::<SurvivorDescObject>()
                .ok_or_else(npe)?;
            let location = body_location_arg(cf, 1)?;
            let items = match &*desc.1 {
                super::exposed_inventory_item::WornItemsObject::Descriptor(items) => items,
                _ => return Err(npe()),
            };
            let item = items
                .borrow()
                .iter()
                .find(|(where_, _)| where_ == &location)
                .map(|(_, item)| item.clone());
            ret(cf, item.map_or(Object::Nil, ud))
        },
        ("zombie.characters.SurvivorDesc", "setTorso") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = desc_string_arg(cf)?;
            with_desc(cf, |d| d.torso = v)?;
            Ok(0)
        },
        // isFemale: `characterGender == FEMALE`; setFemale: setCharacterGender(FEMALE or MALE)
        ("zombie.characters.SurvivorDesc", "isFemale") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.female)?;
            ret_bool(cf, v)
        },
        ("zombie.characters.SurvivorDesc", "setFemale") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            with_desc(cf, |d| d.female = v)?;
            Ok(0)
        },
        // getExtras: `this.extra`. PLACEHOLDER: a copy of the list (the original's is live); its one Lua caller,
        // CharacterCreationMain:onRandomCharacter, clears it, and nothing fills it before a game.
        ("zombie.characters.SurvivorDesc", "getExtras") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.extra.clone())?;
            let items = v.iter().map(|e| Object::str(e)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(items)))))
        },
        ("zombie.characters.SurvivorDesc", "getID") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.id)?;
            ret_int(cf, v)
        },
        ("zombie.characters.SurvivorDesc", "getVoicePrefix") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.voice_prefix.clone())?;
            ret_str(cf, Some(&v))
        },
        ("zombie.characters.SurvivorDesc", "setVoicePrefix") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = desc_string_arg(cf)?;
            with_desc(cf, |d| d.voice_prefix = v)?;
            Ok(0)
        },
        ("zombie.characters.SurvivorDesc", "getVoiceType") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.voice_type)?;
            ret_int(cf, v)
        },
        ("zombie.characters.SurvivorDesc", "setVoiceType") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_desc(cf, |d| d.voice_type = v)?;
            Ok(0)
        },
        ("zombie.characters.SurvivorDesc", "getVoicePitch") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_desc(cf, |d| d.voice_pitch)?;
            ret_float(cf, v)
        },
        ("zombie.characters.SurvivorDesc", "setVoicePitch") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_desc(cf, |d| d.voice_pitch = v)?;
            Ok(0)
        },
        // setProfessionSkills: `getXPBoostMap().clear(); getXPBoostMap().putAll(definition.getXpBoosts())`
        ("zombie.characters.SurvivorDesc", "setProfessionSkills") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let xp = super::exposed_definitions::profession_xp_boosts(s, &cf.get(1))?;
            with_desc(cf, |d| {
                d.xp_boosts = xp.iter().map(|&(p, l)| (p.to_string(), l)).collect();
            })?;
            Ok(0)
        },
        // setCharacterProfession: the field set (kept as the location's text, as saved; null is not ported)
        ("zombie.characters.SurvivorDesc", "setCharacterProfession") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let l = super::exposed_definitions::registry_arg(
                cf,
                1,
                "zombie.scripting.objects.CharacterProfession",
            )?
            .ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: a null SurvivorDesc profession",
                ))
            })?;
            with_desc(cf, |d| d.profession = l.to_string())?;
            Ok(0)
        },
        // zombie.characters.IsoGameCharacter.setFemale: update the attached descriptor.
        ("zombie.characters.IsoSurvivor", "setFemale") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let female = super::exposed_methods::bool_arg(cf, 1)?;
            let survivor = this::<IsoSurvivorObject>(cf)?;
            let survivor = survivor
                .as_any()
                .downcast_ref::<IsoSurvivorObject>()
                .ok_or_else(npe)?;
            let desc = survivor
                .descriptor
                .as_any()
                .downcast_ref::<SurvivorDescObject>()
                .ok_or_else(npe)?;
            desc.0.borrow_mut().female = female;
            Ok(0)
        },
        // IsoGameCharacter.getDescriptor / getInventory
        ("zombie.characters.IsoSurvivor", "getDescriptor") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let me = this::<IsoSurvivorObject>(cf)?;
            let me = me
                .as_any()
                .downcast_ref::<IsoSurvivorObject>()
                .ok_or_else(npe)?;
            ret(cf, Object::Userdata(me.descriptor.clone()))
        },
        ("zombie.characters.IsoSurvivor", "getInventory") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let me = this::<IsoSurvivorObject>(cf)?;
            let me = me
                .as_any()
                .downcast_ref::<IsoSurvivorObject>()
                .ok_or_else(npe)?;
            ret(cf, ud(me.inventory.clone()))
        },
        // zombie.core.Color.set(Color) / set(float, float, float) / set(float, float, float, float): returns this
        ("zombie.core.Color", "set") => |_, _, cf, n| {
            let me = this::<ColorObject>(cf)?;
            let c = me.as_any().downcast_ref::<ColorObject>().ok_or_else(npe)?;
            let v = match n {
                2 => match cf.get(1) {
                    Object::Userdata(u) => match u.as_any().downcast_ref::<ColorObject>() {
                        Some(o) => *o.0.borrow(),
                        None => return Err(type_error("Color", &Object::Userdata(u))),
                    },
                    Object::Nil => return Err(npe()),
                    o => return Err(type_error("Color", &o)),
                },
                4 => Color {
                    r: float_arg(cf, 1)?,
                    g: float_arg(cf, 2)?,
                    b: float_arg(cf, 3)?,
                    a: 1.0,
                },
                5 => Color {
                    r: float_arg(cf, 1)?,
                    g: float_arg(cf, 2)?,
                    b: float_arg(cf, 3)?,
                    a: float_arg(cf, 4)?,
                },
                _ => return Err(arg_count_error(4, n - 1)),
            };
            *c.0.borrow_mut() = v;
            ret(cf, Object::Userdata(me))
        },
        // zombie.core.Color getR/getG/getB/getRedFloat/getGreenFloat/getBlueFloat/getAlphaFloat: the channel
        ("zombie.core.Color", "getR" | "getRedFloat") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColorObject, c, ret_float(cf, c.0.borrow().r))
        },
        ("zombie.core.Color", "getG" | "getGreenFloat") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColorObject, c, ret_float(cf, c.0.borrow().g))
        },
        ("zombie.core.Color", "getB" | "getBlueFloat") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColorObject, c, ret_float(cf, c.0.borrow().b))
        },
        // zombie.core.Color.interp(Color to, float delta, Color dest): `dest = this + (to - this) * delta` per
        // channel, every difference read before dest is written (dest may be this or to)
        ("zombie.core.Color", "interp") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let color = |i| match cf.get(i) {
                Object::Userdata(u) if u.as_any().is::<ColorObject>() => Ok(u),
                Object::Nil => Err(npe()),
                o => Err(type_error("Color", &o)),
            };
            let (me, to) = (color(0)?, color(1)?);
            let delta = float_arg(cf, 2)?;
            let dest = color(3)?;
            let get = |u: &Rc<dyn Userdata>| {
                u.as_any()
                    .downcast_ref::<ColorObject>()
                    .map(|c| *c.0.borrow())
                    .ok_or_else(npe)
            };
            let (this, to) = (get(&me)?, get(&to)?);
            let mut r = to.r - this.r;
            let mut g = to.g - this.g;
            let mut b = to.b - this.b;
            let mut a = to.a - this.a;
            r *= delta;
            g *= delta;
            b *= delta;
            a *= delta;
            let d = dest
                .as_any()
                .downcast_ref::<ColorObject>()
                .ok_or_else(npe)?;
            let mut d = d.0.borrow_mut();
            d.r = this.r + r;
            d.g = this.g + g;
            d.b = this.b + b;
            d.a = this.a + a;
            Ok(0)
        },
        ("zombie.core.Color", "getAlphaFloat") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColorObject, c, ret_float(cf, c.0.borrow().a))
        },
        // getRed/getRedByte etc.: `(int)(channel * 255.0F)`
        ("zombie.core.Color", "getRed" | "getRedByte") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ColorObject,
                c,
                ret_int(cf, (c.0.borrow().r * 255.0) as i32)
            )
        },
        ("zombie.core.Color", "getGreen" | "getGreenByte") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ColorObject,
                c,
                ret_int(cf, (c.0.borrow().g * 255.0) as i32)
            )
        },
        ("zombie.core.Color", "getBlue" | "getBlueByte") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ColorObject,
                c,
                ret_int(cf, (c.0.borrow().b * 255.0) as i32)
            )
        },
        ("zombie.core.Color", "getAlpha" | "getAlphaByte") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ColorObject,
                c,
                ret_int(cf, (c.0.borrow().a * 255.0) as i32)
            )
        },
        // ScriptManager.getItemsTag: getAllItemsWithTag, the list cached per tag: the items of getAllItems that
        // `hasTag(itemTag)`; with no scripts loaded (no client startup) every list is empty.
        ("zombie.scripting.ScriptManager", "getItemsTag") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let tag = registry_arg(cf, 1, "zombie.scripting.objects.ItemTag", "ItemTag")?
                .map_or(Object::Nil, Object::Userdata);
            with_this!(cf, ScriptManagerObject, m, {
                let found = m
                    .tag_to_item_map
                    .borrow()
                    .iter()
                    .find(|(k, _)| k.same(&tag))
                    .map(|(_, v)| v.clone());
                let list = match found {
                    Some(l) => l,
                    None => {
                        let items = super::exposed_game::items_with_tag(s, &tag);
                        let l = ud(Rc::new(ArrayListObject(RefCell::new(items))));
                        m.tag_to_item_map.borrow_mut().push((tag, l.clone()));
                        l
                    }
                };
                ret(cf, list)
            })
        },
        // Core.getScreenModes: the lines of <Lua cache dir>/screenresolution.ini at 1..n. A missing file is created
        // and filled from `Display.getAvailableDisplayModes()` (each new "W x H" once, `"W x H \r\n"`; the window
        // client's monitor modes, `DisplayHost.modes`); with no display (the headless oracles) there are no modes
        // (UNKNOWN whether that call throws: either way the table stays empty and the file stays empty).
        ("zombie.core.Core", "getScreenModes") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = s.platform.new_table();
            // LuaManager.getLuaCacheDir: <cache>/Lua, made with mkdir
            let dir = std::path::Path::new(&s.cache_dir()?).join("Lua");
            if !dir.exists() {
                let _ = std::fs::create_dir(&dir);
            }
            let file = dir.join("screenresolution.ini");
            if !file.exists() {
                // createNewFile; a failure (no Lua folder) is logged and leaves the table empty
                if std::fs::File::create(&file).is_ok() {
                    let mut seen: Vec<String> = Vec::new();
                    let mut text = String::new();
                    for m in core(s).display.modes.borrow().iter() {
                        let resolution = format!("{} x {}", m.width, m.height);
                        if !seen.contains(&resolution) {
                            KahluaTableImpl::rawset(
                                &t,
                                Object::Number(seen.len() as f64 + 1.0),
                                Object::str(&resolution),
                            );
                            text.push_str(&resolution);
                            text.push_str(" \r\n");
                            seen.push(resolution);
                        }
                    }
                    let _ = std::fs::write(&file, text);
                }
            } else if let Ok(bytes) = std::fs::read(&file) {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let mut c = 1.0;
                let mut rest: &str = &text;
                while !rest.is_empty() {
                    let (line, tail) = match rest.find(['\n', '\r']) {
                        Some(i) => {
                            let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                            (&rest[..i], &rest[i + skip..])
                        }
                        None => (rest, ""),
                    };
                    KahluaTableImpl::rawset(
                        &t,
                        Object::Number(c),
                        Object::str(crate::java::trim(line)),
                    );
                    c += 1.0;
                    rest = tail;
                }
            }
            ret(cf, Object::Table(t))
        },
        // IsoCell.getInstance: the static `instance`, set by the constructor (the cell IsoWorld.init loads)
        ("zombie.iso.IsoCell", "getInstance") => |s, _, cf, n| {
            static_args(n, 0)?;
            let cell = s.state.iso_cell.borrow().clone();
            ret(cf, cell.unwrap_or(Object::Nil))
        },
        // Core.getGameMode: the static `gameMode`
        ("zombie.core.Core", "getGameMode") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let mode = s.state.game.borrow().game_mode.clone();
            ret(cf, super::exposed_spawn_select::game_mode_object(s, &mode))
        },
        // Core.isDedicated: `GameServer.server`, false in the client
        ("zombie.core.Core", "isDedicated") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, false)
        },
        ("zombie.core.Core", "getVersion") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&crate::zombie::core::core::get_version()))
        },
        ("zombie.core.Core", "getGameAndBuildVersion") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(
                cf,
                Some(&crate::zombie::core::core::get_game_and_build_version()),
            )
        },
        ("zombie.core.Core", "isTutorial") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_methods::ret_bool(cf, s.state.game.borrow().game_mode == "Tutorial")
        },
        // zombie.core.Core.quitToDesktop: GameWindow closes at the host event loop boundary.
        ("zombie.core.Core", "quitToDesktop") => |s, _, _, n| {
            want_args(n, true, 0)?;
            s.state.close_requested.set(true);
            Ok(0)
        },
        // zombie.core.Core.quit in a game (IsoPlayer.getInstance() != null) and exitToMenu: `exiting = true`, after which
        // IngameState saves and the main menu comes back (the client's menu flow). quit without a player ends the
        // process in the original; no menu script calls it there.
        ("zombie.core.Core", "quit" | "exitToMenu") => |s, _, _, n| {
            want_args(n, true, 0)?;
            s.state.exiting.set(true);
            Ok(0)
        },
        ("zombie.core.Core", "getBulletVersion") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(crate::zombie::core::core::BULLET_VERSION))
        },
        ("zombie.core.Core", "getGitSha") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(crate::zombie::core::core::GIT_REVISION))
        },
        ("zombie.core.Core", "getScreenWidth") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let _ = core(s);
            ret_int(
                cf,
                s.state
                    .ui_runtime
                    .borrow()
                    .viewport
                    .map_or(core_size(s).0, |v| v[0] as i32),
            )
        },
        ("zombie.core.Core", "getScreenHeight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let _ = core(s);
            ret_int(
                cf,
                s.state
                    .ui_runtime
                    .borrow()
                    .viewport
                    .map_or(core_size(s).1, |v| v[1] as i32),
            )
        },
        ("zombie.gameStates.TermsOfServiceState", "fromLua0") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let func = string_arg(cf, 1)?;
            with_this!(cf, TermsOfServiceStateObject, t, {
                t.0.borrow_mut()
                    .from_lua0(func.as_deref())
                    .map_err(Fail::Java)?;
                ret(cf, Object::Nil)
            })
        },
        _ => return None,
    })
}

/// PZMath.min / max(float a, float b[, c, d, e]): `f(a, f(b, f(c, ...)))`.
fn pz_min_max(cf: &FrameRef, n: i32, f: fn(f32, f32) -> f32) -> Ret {
    if !(2..=5).contains(&n) {
        return Err(super::exposed_methods::arg_count_error(2, n));
    }
    let mut v = float_arg(cf, n - 1)?;
    for i in (0..n - 1).rev() {
        v = f(float_arg(cf, i)?, v);
    }
    ret_float(cf, v)
}
