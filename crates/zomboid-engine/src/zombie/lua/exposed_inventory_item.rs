//! zombie.inventory.InventoryItem of a player's loaded inventory as a Lua value: `ItemContainer.getItems` of the
//! player's inventory, with the methods the inventory page reads.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::exposed_item_container::{BagContainerObject, MapContainerObject};

use super::exposed_methods::{
    hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, type_error, want_args,
    ArrayListObject,
};
use super::exposed_player::{equipped_ids, script_of, IsoPlayerObject};
use super::exposer::JavaStatics;
use super::exposer::{class_named, Fail, Imp, JavaObject};
use crate::java;
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::inventory::item_picker_roll::MoveableSprite;
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_complex, script_float, script_int, script_str,
};
use crate::zombie::inventory::types::clothing::ClothingSave;
use crate::zombie::scripting::item::{Item, Value};

pub use super::fluid_container::{fluid_of, LoadedFluid};

const INVENTORY_ITEM: &str = "zombie.inventory.InventoryItem";

/// The Lua lists of a container and of the bags in it, by path (see LoadedItemObject), made by the first getItems.
pub type ItemLists = RefCell<std::collections::HashMap<Vec<usize>, Rc<ArrayListObject>>>;

/// The outermost container an item or a bag lies in: a player's inventory, the container of a map object, or none (a
/// floor item, one just made or taken out: it holds itself).
#[derive(Clone)]
pub enum ItemsRoot {
    Player(Weak<IsoPlayerObject>),
    Map(Weak<MapContainerObject>),
    Loose(Rc<super::item_place::LooseItem>),
}

impl ItemsRoot {
    pub fn same(&self, other: &ItemsRoot) -> bool {
        match (self, other) {
            (ItemsRoot::Player(a), ItemsRoot::Player(b)) => a.ptr_eq(b),
            (ItemsRoot::Map(a), ItemsRoot::Map(b)) => a.ptr_eq(b),
            (ItemsRoot::Loose(a), ItemsRoot::Loose(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
    /// Runs `f` on the root container and its player (None for a map object's).
    pub fn read<R>(
        &self,
        f: impl FnOnce(&ItemContainer, Option<&IsoPlayerObject>) -> Result<R, Fail>,
    ) -> Result<R, Fail> {
        match self {
            ItemsRoot::Player(p) => {
                let p = p.upgrade().ok_or_else(npe)?;
                let player = p.player.borrow();
                f(&player.character.inventory, Some(&p))
            }
            ItemsRoot::Map(m) => {
                let m = m.upgrade().ok_or_else(npe)?;
                let c = m.c.borrow();
                f(&c, None)
            }
            ItemsRoot::Loose(l) => f(&l.c.borrow(), None),
        }
    }
    pub fn write<R>(&self, f: impl FnOnce(&mut ItemContainer) -> R) -> Result<R, Fail> {
        match self {
            ItemsRoot::Player(p) => {
                let p = p.upgrade().ok_or_else(npe)?;
                let mut player = p.player.borrow_mut();
                Ok(f(&mut player.character.inventory))
            }
            ItemsRoot::Map(m) => {
                let m = m.upgrade().ok_or_else(npe)?;
                m.flag_changed();
                let mut c = m.c.borrow_mut();
                Ok(f(&mut c))
            }
            ItemsRoot::Loose(l) => Ok(f(&mut l.c.borrow_mut())),
        }
    }
    pub(super) fn lists<R>(&self, f: impl FnOnce(&ItemLists) -> R) -> Result<R, Fail> {
        match self {
            ItemsRoot::Player(p) => Ok(f(&p.upgrade().ok_or_else(npe)?.inventory.lists)),
            ItemsRoot::Map(m) => Ok(f(&m.upgrade().ok_or_else(npe)?.lists)),
            ItemsRoot::Loose(l) => Ok(f(&l.lists)),
        }
    }
    /// The root container's own Lua value (None: a loose item lies in none).
    pub fn container(&self) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        Ok(match self {
            ItemsRoot::Player(p) => Some(p.upgrade().ok_or_else(npe)?.inventory.clone()),
            ItemsRoot::Map(m) => Some(m.upgrade().ok_or_else(npe)?),
            ItemsRoot::Loose(_) => None,
        })
    }
}

/// Where an item lies: `path[0]` indexes the `items` of `owner`'s container, each further index the inner container's
/// `items` of the bag before it.
#[derive(Clone)]
pub struct Place {
    pub owner: ItemsRoot,
    pub path: Vec<usize>,
}

/// An InventoryItem as a Lua value: the same one wherever the item moves (`item_place`).
pub struct LoadedItemObject {
    pub place: RefCell<Place>,
    class: &'static JavaClass,
    /// InventoryContainer.container as a Lua value (one object, as the field is one ItemContainer)
    bag: RefCell<Option<Weak<BagContainerObject>>>,
    /// the FluidContainer component as a Lua value (one object)
    fluid: RefCell<Option<Weak<super::fluid_container::FluidContainerObject>>>,
    /// `container` when it is one made from Lua (the loot window's floor container), which only lists the item
    pub listed: RefCell<Option<Weak<super::exposed_item_container::ContainerObject>>>,
    /// `worldItem`: the map object it is the floor item of
    pub world_item: RefCell<Option<Weak<super::exposed_player::MapObjectObject>>>,
    /// The same object once its square has let go of it: the item holds it until setWorldItem
    pub removed_world_item: RefCell<Option<Rc<super::exposed_player::MapObjectObject>>>,
    /// `container` was set to null while the item stayed in the container's list (ItemContainer.Remove(String))
    pub no_container: std::cell::Cell<bool>,
    /// `jobType` and `jobDelta`: what a timed action shows on the item (not saved)
    pub job_type: RefCell<Option<String>>,
    pub job_delta: std::cell::Cell<f32>,
    /// `breakSound` once setBreakSound set it, and `description` (not saved)
    pub break_sound: RefCell<Option<Option<String>>>,
    pub description: RefCell<Option<String>>,
}

impl LoadedItemObject {
    pub(super) fn new(
        owner: ItemsRoot,
        path: Vec<usize>,
        t: ItemType,
    ) -> Result<LoadedItemObject, Fail> {
        Ok(LoadedItemObject {
            place: RefCell::new(Place { owner, path }),
            class: class_named(class_of(t)?),
            bag: RefCell::new(None),
            fluid: RefCell::new(None),
            listed: RefCell::new(None),
            world_item: RefCell::new(None),
            removed_world_item: RefCell::new(None),
            no_container: std::cell::Cell::new(false),
            job_type: RefCell::new(None),
            job_delta: std::cell::Cell::new(0.0),
            break_sound: RefCell::new(None),
            description: RefCell::new(None),
        })
    }
    pub(super) fn place(&self) -> Place {
        self.place.borrow().clone()
    }
    pub(super) fn set_place(&self, place: Place) {
        *self.place.borrow_mut() = place;
    }
    fn fluid_container(
        &self,
        me: &Rc<dyn Userdata>,
    ) -> Rc<super::fluid_container::FluidContainerObject> {
        let mut fluid = self.fluid.borrow_mut();
        if let Some(f) = fluid.as_ref().and_then(Weak::upgrade) {
            return f;
        }
        let f = Rc::new(super::fluid_container::FluidContainerObject { item: me.clone() });
        *fluid = Some(Rc::downgrade(&f));
        f
    }
    pub(super) fn bag_container(&self, me: &Rc<dyn Userdata>) -> Rc<BagContainerObject> {
        let mut bag = self.bag.borrow_mut();
        if let Some(b) = bag.as_ref().and_then(Weak::upgrade) {
            return b;
        }
        let b = Rc::new(BagContainerObject { item: me.clone() });
        *bag = Some(Rc::downgrade(&b));
        b
    }
}

impl Userdata for LoadedItemObject {
    fn class(&self) -> &'static JavaClass {
        self.class
    }
    /// InventoryItem.toString: `getFullType() + ":" + super.toString()`
    fn java_to_string(&self) -> String {
        let at = self.place();
        let full = at
            .owner
            .read(|c, _| Ok(item_at(&c.items, &at.path).map(|i| i.full_type.clone())))
            .ok()
            .flatten()
            .unwrap_or_default();
        format!("{full}:{}@{:x}", self.class.name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn not_ported(what: &str) -> Fail {
    Fail::Lua(Throwable::Java {
        class: "java.lang.RuntimeException",
        message: Some(format!("not ported: {what}")),
    })
}

/// zombie.scripting.objects.Item.InstanceItem: the class it makes for the script's ItemType (a KEY_RING type has no
/// branch there: NOT PORTED).
fn class_of(t: ItemType) -> Result<&'static str, Fail> {
    Ok(match t {
        ItemType::Key => "zombie.inventory.types.Key",
        ItemType::WeaponPart => "zombie.inventory.types.WeaponPart",
        ItemType::Container => "zombie.inventory.types.InventoryContainer",
        ItemType::Food => "zombie.inventory.types.Food",
        ItemType::Literature => "zombie.inventory.types.Literature",
        ItemType::AlarmClock => "zombie.inventory.types.AlarmClock",
        ItemType::AlarmClockClothing => "zombie.inventory.types.AlarmClockClothing",
        ItemType::Weapon => "zombie.inventory.types.HandWeapon",
        ItemType::Normal => "zombie.inventory.types.ComboItem",
        ItemType::Clothing => "zombie.inventory.types.Clothing",
        ItemType::Drainable => "zombie.inventory.types.DrainableComboItem",
        ItemType::Radio => "zombie.inventory.types.Radio",
        ItemType::Moveable => "zombie.inventory.types.Moveable",
        ItemType::Map => "zombie.inventory.types.MapItem",
        ItemType::Animal => "zombie.inventory.types.AnimalInventoryItem",
        ItemType::KeyRing => return Err(not_ported("Item.InstanceItem of a KEY_RING type")),
    })
}

/// getCategory of each class (`mainCategory`, which nothing sets, else the class's own; InventoryItem's "Item")
pub fn category(class: &str) -> &'static str {
    match class.rsplit('.').next().unwrap_or_default() {
        "Key" => "Key",
        "WeaponPart" => "WeaponPart",
        "InventoryContainer" => "Container",
        "Food" => "Food",
        "Literature" => "Literature",
        "AlarmClock" | "AlarmClockClothing" => "AlarmClock",
        "HandWeapon" => "Weapon",
        "Clothing" => "Clothing",
        "AnimalInventoryItem" => "Animal",
        _ => "Item",
    }
}

/// The item at `path` (see LoadedItemObject) in `items`.
pub fn item_at<'a>(items: &'a [InventoryItem], path: &[usize]) -> Option<&'a InventoryItem> {
    let (first, rest) = path.split_first()?;
    let mut item = items.get(*first)?;
    for i in rest {
        let ItemKind::Container(bag) = &item.kind else {
            return None;
        };
        item = bag.container.items.get(*i)?;
    }
    Some(item)
}

/// `item_at` for writing.
fn item_at_mut<'a>(
    items: &'a mut [InventoryItem],
    path: &[usize],
) -> Option<&'a mut InventoryItem> {
    let (first, rest) = path.split_first()?;
    let mut item = items.get_mut(*first)?;
    for i in rest {
        let ItemKind::Container(bag) = &mut item.kind else {
            return None;
        };
        item = bag.container.items.get_mut(*i)?;
    }
    Some(item)
}

/// Runs `f` on the item at a place, writable.
pub(super) fn write_item<R>(
    at: &Place,
    f: impl FnOnce(&mut InventoryItem) -> R,
) -> Result<R, Fail> {
    at.owner
        .write(|c| item_at_mut(&mut c.items, &at.path).map(f))?
        .ok_or_else(npe)
}

/// Runs `f` on the receiver's item, writable.
fn with_item_mut<R>(cf: &FrameRef, f: impl FnOnce(&mut InventoryItem) -> R) -> Result<R, Fail> {
    let u = item_arg(cf, 0)?;
    let o = u
        .as_any()
        .downcast_ref::<LoadedItemObject>()
        .ok_or_else(npe)?;
    write_item(&o.place(), f)
}

/// The inner container of the bag at `path` in `items`.
pub fn bag_at_mut<'a>(
    items: &'a mut [InventoryItem],
    path: &[usize],
) -> Option<&'a mut ItemContainer> {
    let (first, rest) = path.split_first()?;
    let ItemKind::Container(bag) = &mut items.get_mut(*first)?.kind else {
        return None;
    };
    let mut c = &mut bag.container;
    for i in rest {
        let ItemKind::Container(bag) = &mut c.items.get_mut(*i)?.kind else {
            return None;
        };
        c = &mut bag.container;
    }
    Some(c)
}

/// ItemContainer.getItems of the root container (`path` empty) or of the inner container of the bag at `path`: its
/// `items` list (one list per container, made on the first call).
pub fn list_for(root: &ItemsRoot, path: &[usize]) -> Result<Rc<ArrayListObject>, Fail> {
    if let Some(l) = root.lists(|l| l.borrow().get(path).cloned())? {
        return Ok(l);
    }
    let v = root.read(|c, _| {
        let items: &[InventoryItem] = if path.is_empty() {
            &c.items
        } else {
            match item_at(&c.items, path) {
                Some(InventoryItem {
                    kind: ItemKind::Container(bag),
                    ..
                }) => &bag.container.items,
                _ => return Err(npe()),
            }
        };
        items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let mut item_path = path.to_vec();
                item_path.push(index);
                let o = LoadedItemObject::new(root.clone(), item_path, item.item_type)?;
                Ok(Object::Userdata(Rc::new(o)))
            })
            .collect::<Result<Vec<_>, Fail>>()
    })?;
    let l = Rc::new(ArrayListObject(RefCell::new(v)));
    root.lists(|ls| ls.borrow_mut().insert(path.to_vec(), l.clone()))?;
    Ok(l)
}

/// ItemContainer.getItems of a player's inventory.
pub fn items_list(p: &Rc<IsoPlayerObject>) -> Result<Rc<ArrayListObject>, Fail> {
    list_for(&ItemsRoot::Player(Rc::downgrade(p)), &[])
}

/// The Lua object of the item at `path`: the one its container's list holds.
pub fn item_object(root: &ItemsRoot, path: &[usize]) -> Result<Object, Fail> {
    let (last, parent) = path.split_last().ok_or_else(npe)?;
    if let (ItemsRoot::Loose(l), true) = (root, parent.is_empty()) {
        return l.object(root);
    }
    let l = list_for(root, parent)?;
    let o = l.0.borrow().get(*last).cloned().ok_or_else(npe)?;
    Ok(o)
}

/// The item object at argument `i` (any other value: the Java argument conversion's type error).
pub fn item_arg(cf: &FrameRef, i: i32) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<LoadedItemObject>() => Ok(u),
        Object::Nil => Err(npe()),
        o => Err(type_error(INVENTORY_ITEM, &o)),
    }
}

/// Runs `f` on the receiver's item and the player whose inventory it is in (None: a map object's container).
pub(super) fn with_item<R>(
    cf: &FrameRef,
    f: impl FnOnce(&InventoryItem, Option<&IsoPlayerObject>) -> Result<R, Fail>,
) -> Result<R, Fail> {
    with_item_arg(cf, 0, f)
}

pub(super) fn with_item_arg<R>(
    cf: &FrameRef,
    i: i32,
    f: impl FnOnce(&InventoryItem, Option<&IsoPlayerObject>) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let u = item_arg(cf, i)?;
    let o = u
        .as_any()
        .downcast_ref::<LoadedItemObject>()
        .ok_or_else(npe)?;
    let at = o.place();
    at.owner
        .read(|c, p| f(item_at(&c.items, &at.path).ok_or_else(npe)?, p))
}

/// Runs `f` on the receiver's item and its script.
fn with_script<R>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&InventoryItem, &Item) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let shared = client
        .shared
        .get()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    with_item(cf, |i, _| {
        let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
        f(i, script)
    })
}

/// IsoGameCharacter.isEquipped(item): worn (`wornItems.contains`) or in a hand.
pub fn is_equipped(p: &IsoPlayerObject, cf: &FrameRef, i: i32) -> Result<bool, Fail> {
    if matches!(cf.get(i), Object::Userdata(u) if p.away.borrow().contains(&u)) {
        return Ok(true);
    }
    // another player's item: its id is matched the same way (ids are unique in a save)
    let (id, held) = with_item_arg(cf, i, |item, owner| Ok((item.id, owner.is_some())))?;
    Ok(held && equipped_ids(&p.player.borrow()).contains(&id))
}

/// The registry id of a JavaObject argument of class `class`.
/// zombie.inventory.InventoryItem.hasTag, `id` an ItemTag
pub(super) fn item_has_tag(s: &Rc<JavaStatics>, i: &InventoryItem, id: &str) -> Result<bool, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
    Ok(has_tag(script, id))
}

pub(super) fn registry_arg(cf: &FrameRef, i: i32, class: &str) -> Result<&'static str, Fail> {
    match cf.get(i) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<JavaObject>()
            .filter(|o| o.class.name == class)
            .map(|o| o.id)
            .ok_or_else(|| type_error(class, &Object::Userdata(u.clone()))),
        Object::Nil => Err(npe()),
        o => Err(type_error(class, &o)),
    }
}

/// zombie.core.textures.Texture.trygetTexture: getSharedTexture(name), else the file `media/textures/<name>.png`
/// (loaded through getSharedTexture's file branch; the double-dot check and the asset flags are not modelled).
pub(super) fn try_get_texture(s: &Rc<JavaStatics>, name: &str) -> Result<Option<TextureRef>, Fail> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| not_ported("Texture before the startup"))?;
    let mut textures = client.textures.borrow_mut();
    if let Some(t) = textures.get_shared_texture(&client.fs, Some(name)) {
        return Ok(Some(t));
    }
    let mut file = format!("media/textures/{name}");
    if !name.ends_with(".png") {
        file.push_str(".png");
    }
    Ok(textures.get_shared_texture(&client.fs, Some(&file)))
}

/// `Texture.getSharedTexture("media/inventory/Question_On.png")`
pub(super) fn question_texture(s: &Rc<JavaStatics>) -> Result<Option<TextureRef>, Fail> {
    let client = s.state.client.borrow().clone();
    let client = client.ok_or_else(|| not_ported("Texture before the startup"))?;
    let mut textures = client.textures.borrow_mut();
    Ok(textures.get_shared_texture(&client.fs, Some("media/inventory/Question_On.png")))
}

/// InventoryItem.texture of a loaded item: `Texture.trygetTexture("Item_" + icon)`, else Question_On.png, both for
/// the classes whose constructor takes the texture name (Key, WeaponPart, InventoryContainer, Radio: the script's
/// icon, "None" by default) and for those taking the script's normalTexture (set the same way by the Icon parameter;
/// null without one). Clothing (and AlarmClockClothing) take `"Item_" + icon.replace(".png", "") + col`, `col`
/// empty since no installed script has palette choices; then InventoryItem.synchWithVisual (run by Clothing.load)
/// replaces it with `IconsForTexture[modelIndex]` when the item has a model index.
pub(super) fn texture(
    s: &Rc<JavaStatics>,
    item: &InventoryItem,
    class: &str,
) -> Result<Option<TextureRef>, Fail> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let shared = client
        .shared
        .get()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let script = script_of(&shared.scripts, item).map_err(|e| not_ported(&e))?;
    let question = || {
        client
            .textures
            .borrow_mut()
            .get_shared_texture(&client.fs, Some("media/inventory/Question_On.png"))
    };
    if let ItemKind::Moveable(m) = &item.kind {
        if let Some(t) = moveable_texture(s, script, &m.world_sprite)? {
            return Ok(Some(t));
        }
    }
    // InventoryItem.synchWithVisual: `getIconsForTexture().get(modelIndex)` (each piece trimmed by DoParam)
    let icons: Vec<&str> = script_complex(script, "iconsfortexture")
        .map(|i| {
            crate::java::split_char(i, ';')
                .into_iter()
                .map(crate::java::trim)
                .collect()
        })
        .unwrap_or_default();
    // the second half of synchWithVisual: a piece of clothing or a bag whose look picks one of several textures
    if let (Some(v), ItemKind::Clothing(..) | ItemKind::Container(_)) = (&item.visual, &item.kind) {
        super::exposed_boot::load_clothing_assets(s)?;
        let assets = s.state.menu_clothing_assets.borrow();
        let index = shared.item_by_full_type.get(&item.full_type);
        let asset = index.and_then(|at| assets.as_ref()?.0.get(*at)?.as_ref());
        if asset.ok_or_else(npe)?.base_textures.len() > 1 || v.texture_choice > -1 {
            let pick = |i: i32| usize::try_from(i).ok().and_then(|i| icons.get(i).copied());
            let icon = pick(v.base_texture).or_else(|| pick(v.texture_choice));
            if let Some(icon) = icon.filter(|i| !java::trim(i).is_empty()) {
                return Ok(try_get_texture(s, &format!("Item_{icon}"))?.or_else(question));
            }
        }
    }
    if item.model_index != -1 && !icons.is_empty() {
        let icon = usize::try_from(item.model_index)
            .ok()
            .and_then(|i| icons.get(i).copied())
            .ok_or_else(|| not_ported("IconsForTexture.get(modelIndex) out of range"))?;
        if !crate::zombie::util::string_utils::is_null_or_whitespace(Some(icon)) {
            return Ok(try_get_texture(s, &format!("Item_{icon}"))?.or_else(question));
        }
    }
    if item.texture.is_none()
        && matches!(
            item.item_type,
            ItemType::Clothing | ItemType::AlarmClockClothing
        )
    {
        // Clothing(module, name, type, "Item_" + icon.replace(".png", "") + col, ...): InventoryItem(String tex)
        let icon = script_complex(script, "icon")
            .unwrap_or("None")
            .replace(".png", "");
        if let Some(t) = try_get_texture(s, &format!("Item_{icon}"))? {
            return Ok(Some(t));
        }
        let mut textures = client.textures.borrow_mut();
        return Ok(textures.get_shared_texture(&client.fs, Some("media/inventory/Question_On.png")));
    }
    let icon = script_complex(script, "icon");
    // Food.getTex: burnt, rotten (`age >= offAgeMax`), cooked, from the script's specialTextures; a missing one is the
    // plain texture
    if let (ItemKind::Food(f), Some(i)) = (&item.kind, icon) {
        let suffixes: &[&str] = if f.burnt {
            &["Overdone", "Burnt", "_Burnt"]
        } else if f.age >= f.off_age_max as f32 {
            &["Rotten", "Spoiled", "_Rotten"]
        } else if f.cooked {
            &["Cooked"]
        } else {
            &[]
        };
        for suffix in suffixes {
            if let Some(t) = try_get_texture(s, &format!("Item_{i}{suffix}"))? {
                return Ok(Some(t));
            }
        }
    }
    // the one setTexture gave it, which a save keeps
    if let Some(name) = &item.texture {
        let mut textures = client.textures.borrow_mut();
        return Ok(textures.get_shared_texture(&client.fs, Some(name)));
    }
    // Item.normalTexture without an icon texture: the first of IconsForTexture
    if let (None, Some(first)) = (icon, icons.first()) {
        return Ok(try_get_texture(s, &format!("Item_{first}"))?.or_else(question));
    }
    let by_name = class.ends_with(".Key")
        || class.ends_with(".WeaponPart")
        || class.ends_with(".InventoryContainer")
        || class.ends_with(".Radio");
    let icon = match (icon, by_name) {
        (Some(i), _) => i.to_string(),
        (None, true) => "None".to_string(),
        (None, false) => return Ok(None),
    };
    if let Some(t) = try_get_texture(s, &format!("Item_{icon}"))? {
        return Ok(Some(t));
    }
    let mut textures = client.textures.borrow_mut();
    Ok(textures.get_shared_texture(&client.fs, Some("media/inventory/Question_On.png")))
}

/// The texture zombie.inventory.types.Moveable.ReadFromWorldSprite (and getCustomIcon) gives an item: the flatpack's
/// for a part of a grid; for the others the tile's own icon, or one by `MoveType`, when the script's icon is the
/// plain one. None: the script's stays.
pub(super) fn moveable_texture(
    s: &Rc<JavaStatics>,
    script: &Item,
    sprite: &str,
) -> Result<Option<TextureRef>, Fail> {
    let read = super::exposed_sprites::with_sprites(s, |t| {
        let Some(r) = t.sprites.named_map.get(sprite).copied() else {
            return Ok(None);
        };
        let p = &t.sprites.sprite(r).properties;
        let move_type = p.get(&t.alias, "MoveType").map(str::to_string);
        Ok(MoveableSprite::of(&t.sprites, &t.alias, r).map(|m| (m.flatpack, move_type)))
    });
    // no world loaded: no sprite
    let Some((flatpack, move_type)) = read.unwrap_or(None) else {
        return Ok(None);
    };
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = |name: &str| {
        let mut textures = client.textures.borrow_mut();
        textures.get_shared_texture(&client.fs, Some(name))
    };
    if flatpack {
        return Ok(shared("Item_Flatpack").or(question_texture(s)?));
    }
    if let Some(icon) = script_complex(script, "icon") {
        if icon != "Moveable_object" && try_get_texture(s, &format!("Item_{icon}"))?.is_some() {
            return Ok(None);
        }
    }
    if let Some(t) = shared(sprite) {
        return Ok(Some(client.textures.borrow_mut().split_icon(&t)));
    }
    let name = match move_type.as_deref() {
        None => "Item_Moveable_object",
        Some("WallObject") => "Item_Moveable_wallobject",
        Some("WindowObject") => "Item_Moveable_windowobject",
        Some("Window") => "Item_Moveable_window",
        Some("FloorTile") => "Item_Moveable_floortile",
        Some("FloorRug") => "Item_Moveable_floorrug",
        Some("Vegitation") => "Item_Moveable_vegitation",
        Some(_) => sprite,
    };
    Ok(shared(name).or(question_texture(s)?))
}

/// zombie.inventory.types.Moveable.getName, with the names ReadFromWorldSprite gives an item of a sprite without a
/// `CustomItem`: `GroupName CustomName` and, for a part of a grid, ` (n/count)`. Radio's ReadFromWorldSprite names none.
fn moveable_name(
    s: &Rc<JavaStatics>,
    t: &mut crate::zombie::core::translator::Translator,
    item: &InventoryItem,
    script: &Item,
    sprite: &str,
    name: String,
) -> Result<String, Fail> {
    let read = super::exposed_sprites::with_sprites(s, |t| {
        let named = t.sprites.named_map.get(sprite).copied();
        let Some(r) = named.filter(|r| MoveableSprite::of(&t.sprites, &t.alias, *r).is_some())
        else {
            return Ok(None);
        };
        let spr = t.sprites.sprite(r);
        let p = &spr.properties;
        if p.has_str(&t.alias, "CustomItem") {
            return Ok(None);
        }
        let custom = match (p.get(&t.alias, "GroupName"), p.get(&t.alias, "CustomName")) {
            (Some(g), Some(c)) => format!("{g} {c}"),
            (None, Some(c)) => c.to_string(),
            _ => "Moveable Object".to_string(),
        };
        let part = spr.sprite_grid.map_or(String::new(), |g| {
            let g = t.sprites.grid(g);
            if p.has_str(&t.alias, "ForceSingleItem") {
                return " (1/1)".to_string();
            }
            let id = g.get_sprite_index(r).map_or(0, |i| i + 1);
            format!(" ({id}/{})", g.get_sprite_count())
        });
        Ok(Some((custom, part)))
    });
    let read = read
        .unwrap_or(None)
        .filter(|_| matches!(item.kind, ItemKind::Moveable(_)));
    let own = match &read {
        Some((custom, part)) => format!("{custom}{part}"),
        None => name,
    };
    if matches!(&item.kind, ItemKind::Radio(_, r) if r.device_data.as_ref().is_some_and(|d| d.is_turned_on))
    {
        let on = t
            .get_text("Tooltip_activated", &[])
            .map_err(|e| not_ported(&e))?;
        return t
            .get_text(
                "IGUI_ClothingNaming",
                &[FormatArg::Str(on), FormatArg::Str(own)],
            )
            .map_err(|e| not_ported(&e));
    }
    if has_tag(script, "base:usedisplayname") {
        let shown = script_str(script, "displayName").map(str::to_string);
        return Ok(shown.unwrap_or_else(|| script.full_name()));
    }
    Ok(match read {
        Some((custom, part)) if custom != "Moveable Object" => {
            t.get_moveable_display_name(&custom) + &part
        }
        _ => own,
    })
}

/// InventoryItem.getFullType of a loaded item: Moveable.load renames an item after its world sprite, unless the
/// sprite names a `CustomItem`.
fn full_type(s: &Rc<JavaStatics>, item: &InventoryItem) -> String {
    let (ItemKind::Moveable(m) | ItemKind::Radio(m, _)) = &item.kind else {
        return item.full_type.clone();
    };
    let custom = super::exposed_sprites::with_sprites(s, |t| {
        let r = t.sprites.named_map.get(&m.world_sprite).copied();
        let has = |r| (t.sprites.sprite(r).properties).has_str(&t.alias, "CustomItem");
        Ok(r.is_some_and(has))
    });
    let (module, ty) = item
        .full_type
        .split_once('.')
        .unwrap_or(("", &item.full_type));
    // no world loaded: nothing is known of the sprite
    if custom.unwrap_or(true)
        || java::trim(&m.world_sprite).is_empty()
        || ty.eq_ignore_ascii_case(&m.world_sprite)
    {
        return item.full_type.clone();
    }
    format!("{module}.{}", m.world_sprite)
}

/// InventoryItem.getTex of a loaded item
pub(super) fn item_tex(
    s: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
) -> Result<Option<TextureRef>, Fail> {
    super::item_place::read_item(u, |i| texture(s, i, u.class().name))
}

/// Translator.getFluidText
pub(super) fn script_fluid_text(s: &Rc<JavaStatics>, key: &str) -> Result<String, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let text = client.translator.borrow().get_fluid_text(key);
    Ok(text)
}

/// What UIElement.DrawItemIcon reads of an item.
pub(super) struct ItemIcon {
    /// getTex()
    pub tex: Option<TextureRef>,
    /// getR(), getG(), getB()
    pub color: [f32; 3],
    /// getTextureColorMask()
    pub color_mask: Option<TextureRef>,
    /// getTextureFluidMask() with the fluid container's amount over its capacity and colour
    pub fluid_mask: Option<(TextureRef, f32, [f32; 3])>,
}

pub(super) fn item_icon(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<ItemIcon, Fail> {
    if !u.as_any().is::<LoadedItemObject>() {
        return Err(not_ported("UIElement.DrawItemIcon of this item"));
    }
    let color = super::item_state::item_colour(s, u)?;
    super::container_items::with_script_and_all(s, u, |item, script, _| {
        use super::item_tooltip::{icon_fluid, mask_texture};
        let fluid = match mask_texture(s, script_complex(script, "iconfluidmask"))? {
            Some(mask) => icon_fluid(s, item)?.map(|(ratio, c)| (mask, ratio, c)),
            None => None,
        };
        Ok(ItemIcon {
            tex: texture(s, item, u.class().name)?,
            color,
            color_mask: mask_texture(s, script_str(script, "iconColorMask"))?,
            fluid_mask: fluid,
        })
    })?
}

/// The mask texture the script's `param` names, as a Lua value.
fn icon_mask(s: &Rc<JavaStatics>, cf: &FrameRef, param: &str) -> super::exposer::Ret {
    let u = item_arg(cf, 0)?;
    let mask = super::container_items::with_script_and_all(s, &u, |_, script, _| {
        let icon =
            script_str(script, param).or_else(|| script_complex(script, &param.to_lowercase()));
        super::item_tooltip::mask_texture(s, icon)
    })??;
    ret(cf, super::instance_item::texture_value(s, mask.as_ref()))
}

/// `name`: the saved one, else `originalName` (the script's translated display name).
pub(super) fn display_name(item: &InventoryItem, script: &Item) -> String {
    match &item.name {
        Some(n) => n.clone(),
        None => match script.get("displayName") {
            Some(Value::Str(Some(n))) => n.clone(),
            _ => item.full_type.clone(),
        },
    }
}

/// BloodClothingType.getCoveredParts of the script's BloodLocation; None without one.
pub(super) fn blood_parts(script: &Item) -> Result<Option<Vec<usize>>, Fail> {
    use crate::zombie::inventory::runtime::clothing::{covered_parts, parse_blood_location};
    script_complex(script, "bloodlocation")
        .map(|v| covered_parts(&parse_blood_location(v)).map_err(|e| not_ported(&e)))
        .transpose()
}

/// The sum of ItemVisual.getBlood or getDirt of the parts, each times `scale`.
pub(super) fn part_sum(bytes: &Option<[i8; 18]>, parts: &[usize], scale: f32) -> f32 {
    let Some(b) = bytes else {
        return 0.0;
    };
    let of = |p: &usize| f32::from(b[*p] as u8) / 255.0f32 * scale;
    parts.iter().fold(0.0f32, |sum, p| sum + of(p))
}

/// zombie.inventory.types.Clothing.getName: Dirty (`dirtyness > 15`), Bloody (`bloodLevel > 25`), Soaked
/// (`wetness >= 100`) or Wet (`> 25`), Broken or Worn (`condition < conditionMax / 3`), joined through
/// IGUI_ClothingNaming (the fields as loaded; a fluid container was refused above).
fn clothing_name(
    client: &crate::zombie::game_window::ClientStartup,
    item: &InventoryItem,
    script: &Item,
    c: &ClothingSave,
    name: String,
) -> Result<String, Fail> {
    let mut t = client.translator.borrow_mut();
    let mut text = |k: &str| t.get_text(k, &[]).map_err(|e| not_ported(&e));
    let mut prefix = String::new();
    let mut dirtyness = c.dirtyness.unwrap_or(0.0);
    let mut blood_level = c.blood_level.unwrap_or(0.0);
    // InventoryItem.synchWithVisual, which ends Clothing.load: BloodClothingType.calcTotalBloodLevel, calcTotalDirtLevel
    let parts = blood_parts(script)?;
    if let (Some(v), Some(parts)) = (&item.visual, parts) {
        blood_level = part_sum(&v.blood, &parts, 100.0) / parts.len().max(1) as f32;
        dirtyness = part_sum(&v.dirt, &parts, 100.0) / parts.len().max(1) as f32;
    }
    if dirtyness > 15.0f32 {
        prefix += &(text("IGUI_ClothingName_Dirty")? + ", ");
    }
    if blood_level > 25.0f32 {
        prefix += &(text("IGUI_ClothingName_Bloody")? + ", ");
    }
    if c.wetness >= 100.0f32 {
        prefix += &(text("IGUI_ClothingName_Soaked")? + ", ");
    } else if c.wetness > 25.0f32 {
        prefix += &(text("IGUI_ClothingName_Wet")? + ", ");
    }
    if item.broken.unwrap_or(false) {
        prefix += &(text("Tooltip_Clothing_broken")? + ", ");
    } else if (item.condition as f32) < item.condition_max as f32 / 3.0f32 {
        prefix += &(text("IGUI_ClothingName_Worn")? + ", ");
    }
    finish_name(&mut t, prefix, name)
}

/// The end of getName: `prefix` without its last ", ", trimmed; the name alone, or IGUI_ClothingNaming(prefix, name).
fn finish_name(
    t: &mut crate::zombie::core::translator::Translator,
    prefix: String,
    name: String,
) -> Result<String, Fail> {
    prefixed(t, "IGUI_ClothingNaming", prefix, name)
}

fn prefixed(
    t: &mut crate::zombie::core::translator::Translator,
    key: &str,
    mut prefix: String,
    name: String,
) -> Result<String, Fail> {
    if prefix.chars().count() > 2 {
        prefix = prefix.chars().take(prefix.chars().count() - 2).collect();
    }
    let prefix = crate::java::trim(&prefix).to_string();
    if prefix.is_empty() {
        return Ok(name);
    }
    t.get_text(key, &[FormatArg::Str(prefix), FormatArg::Str(name)])
        .map_err(|e| not_ported(&e))
}

/// `((InventoryContainer)item).getItemContainer()`; None for another item
pub(super) fn bag_container_of(u: &Rc<dyn Userdata>) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    if !super::item_place::read_item(u, |i| Ok(matches!(i.kind, ItemKind::Container(_))))? {
        return Ok(None);
    }
    let o = u.as_any().downcast_ref::<LoadedItemObject>();
    Ok(Some(o.ok_or_else(npe)?.bag_container(u)))
}

/// InventoryItem.getName(null) and the overrides of Clothing, Food and Moveable.
pub(super) fn item_name(s: &Rc<JavaStatics>, item: &InventoryItem) -> Result<String, Fail> {
    let client = s
        .state
        .client
        .borrow()
        .clone()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let shared = client
        .shared
        .get()
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let script = script_of(&shared.scripts, item).map_err(|e| not_ported(&e))?;
    let name = display_name(item, script);
    if let Some(f) = fluid_of(item) {
        return fluid_name(s, &f, has_tag(script, "base:omitemptyfromname"));
    }
    if let ItemKind::Clothing(c, _) = &item.kind {
        return clothing_name(&client, item, script, c, name);
    }
    let mut t = client.translator.borrow_mut();
    let mut text = |k: &str| t.get_text(k, &[]).map_err(|e| not_ported(&e));
    if let ItemKind::Food(f) = &item.kind {
        let mut prefix = String::new();
        let mut add = |k: &str| -> Result<(), Fail> {
            prefix += &(text(k)? + ", ");
            Ok(())
        };
        // isFertilized (an egg's fertilizedTime) is not read: false
        if f.burnt {
            add("Tooltip_food_Burnt")?;
        } else if f.off_age < 1_000_000_000 && f.age < f.off_age as f32 {
            add("Tooltip_food_Fresh")?;
        } else if f.off_age_max < 1_000_000_000 && f.age >= f.off_age_max as f32 {
            add("Tooltip_food_Rotten")?;
        } else if f.off_age_max < 1_000_000_000 && f.age >= f.off_age as f32 {
            add("Tooltip_food_Stale")?;
        }
        let hide = has_tag(script, "base:hidecooked");
        if f.cooked && !f.burnt && !hide {
            add(if has_tag(script, "base:grilled") {
                "Tooltip_food_Grilled"
            } else if has_tag(script, "base:toastable") {
                "Tooltip_food_Toasted"
            } else {
                "Tooltip_food_Cooked"
            })?;
        } else if f.is_cookable && !f.burnt && !hide && !has_tag(script, "base:hideuncooked") {
            add("Tooltip_food_Uncooked")?;
        }
        if f.frozen {
            add("Tooltip_food_Frozen")?;
        }
        return prefixed(&mut t, "IGUI_FoodNaming", prefix, name);
    }
    if let ItemKind::Moveable(m) | ItemKind::Radio(m, _) = &item.kind {
        return moveable_name(s, &mut t, item, script, &m.world_sprite, name);
    }
    if item.remote_control_id != -1 {
        return t
            .get_text("IGUI_ItemNameControllerLinked", &[FormatArg::Str(name)])
            .map_err(|e| not_ported(&e));
    }
    let mechanic = script_int(script, "vehicleType");
    let mut text = |k: &str| t.get_text(k, &[]).map_err(|e| not_ported(&e));
    let kind = if mechanic > 0 {
        Some(text(&format!("IGUI_VehicleType_{mechanic}"))?)
    } else {
        None
    };
    let mut prefix = String::new();
    // getBloodLevel: 0, HandWeapon's and InventoryContainer's
    let blood_level = match (&item.kind, &item.visual) {
        (ItemKind::Weapon(w), _) => w.blood_level,
        (ItemKind::Container(_), Some(v)) => {
            part_sum(&v.blood, &blood_parts(script)?.unwrap_or_default(), 1.0)
        }
        _ => 0.0,
    };
    if blood_level > 0.25f32 {
        prefix += &(text("IGUI_ClothingName_Bloody")? + ", ");
    }
    if item.broken.unwrap_or(false) {
        prefix += &(text("Tooltip_broken")? + ", ");
    } else if (item.condition as f32) < item.condition_max as f32 / 3.0f32 {
        prefix += &(text("IGUI_Name_Worn")? + ", ");
    }
    let attributes = super::item_tooltip::Attributes::of(item);
    let sharpness = attributes.sharpness(item);
    if !item.broken.unwrap_or(false) && attributes.sharpness.is_some() && sharpness < 0.33333334f32
    {
        let key = if sharpness <= 0.0 {
            "Tooltip_blunt"
        } else {
            "Tooltip_dull"
        };
        prefix += &(text(key)? + ", ");
    }
    if matches!(item.item_type, ItemType::Drainable | ItemType::WeaponPart)
        && item.uses as f32 * script_float(script, "useDelta") <= 0.0f32
    {
        prefix += &(text("ContextMenu_Empty")? + ", ");
    }
    if item.activated && matches!(script.get("activatedItem"), Some(Value::Bool(true))) {
        prefix += &(text("Tooltip_activated")? + ", ");
    }
    let name = match kind {
        Some(k) => t
            .get_text(
                "IGUI_ItemNameMechanicalType",
                &[FormatArg::Str(name), FormatArg::Str(k)],
            )
            .map_err(|e| not_ported(&e))?,
        None => name,
    };
    finish_name(&mut t, prefix, name)
}

/// zombie.entity.components.fluids.FluidContainer.getUiName
pub(super) fn fluid_name(
    s: &Rc<JavaStatics>,
    f: &LoadedFluid,
    omit_empty: bool,
) -> Result<String, Fail> {
    use super::item_tooltip::{fluid_def, tainted_water_text, FluidDef};
    let text = |key: &str| script_fluid_text(s, key);
    let container = text(&format!("Fluid_Container_{}", f.container_name))?;
    let mut visible: Vec<(&str, f32, FluidDef)> = Vec::new();
    for (name, amount) in &f.fluids {
        if let Some(def) = fluid_def(s, name)? {
            visible.push((name, *amount, def));
        }
    }
    // isPoisonous, contains(TaintedWater) and getPoisonEffect() != None (a script's Poison block names an effect)
    let poisonous = visible.iter().any(|v| v.2.poisonous);
    let has_tainted = visible.iter().any(|v| v.0 == "TaintedWater");
    let show_tainted = tainted_water_text(s);
    let mut ui_is_poisonous = poisonous;
    if !show_tainted {
        let tainted = visible.iter().rposition(|v| v.0 == "TaintedWater");
        let real_poison =
            (visible.iter()).any(|v| v.0 != "TaintedWater" && (v.2.is("Poisons") || v.2.poisonous));
        if let Some(i) = tainted {
            let name = &visible[i].2.display_name;
            let same =
                (visible.iter().enumerate()).any(|(k, v)| k != i && v.2.display_name == *name);
            if same {
                visible.remove(i);
            }
        }
        if !real_poison {
            ui_is_poisonous = false;
        }
    }
    let named = |key: &str, args: &[&str]| {
        let mut all = vec![FormatArg::Str(container.clone())];
        all.extend(args.iter().map(|a| FormatArg::Str(a.to_string())));
        super::exposed_methods::translator_get_text(s, key, &all)
    };
    let one = |name: &str| named("Fluid_HoldingOneType", &[name]);
    let tainted_end = |name: String, tainted: bool| {
        Ok(if tainted && show_tainted {
            name + " " + &text("Fluid_Tainted")?
        } else {
            name
        })
    };
    match visible.as_slice() {
        [] if omit_empty => Ok(container),
        [] => named("Fluid_HoldingNone", &[]),
        [(_, _, def)] => {
            // getPrimaryFluid: of every fluid, the first with the largest amount
            let mut primary = f.fluids.first();
            for x in &f.fluids {
                if primary.is_some_and(|p| x.1 > p.1) {
                    primary = Some(x);
                }
            }
            let tainted = primary.is_some_and(|p| p.0 == "TaintedWater");
            let name = tainted_end(one(&def.display_name)?, tainted)?;
            Ok(if f.can_player_empty {
                name
            } else {
                name + " " + &text("Fluid_Sealed")?
            })
        }
        [a, b] if ui_is_poisonous => {
            let shown = if a.2.is("Poisons") { b } else { a };
            tainted_end(one(&shown.2.display_name)?, has_tainted && poisonous)
        }
        [a, b] => {
            let (less, more) = if a.1 < b.1 { (a, b) } else { (b, a) };
            let names = [less.2.display_name.as_str(), more.2.display_name.as_str()];
            let name = if names[0] == names[1] {
                one(names[0])?
            } else {
                named("Fluid_HoldingTwoTypes", &names)?
            };
            tainted_end(name, has_tainted && poisonous)
        }
        fluids => {
            let mut all_beverages = true;
            let mut alcoholics = 0;
            for (_, _, d) in fluids {
                if !d.is("Beverage") {
                    all_beverages = d.is("Poisons");
                }
                if d.is("Beverage") && d.is("Alcoholic") {
                    alcoholics += 1;
                }
            }
            one(&text(if !all_beverages {
                "Fluid_Mixed_Fluids"
            } else if alcoholics >= 2 {
                "Fluid_Cocktail"
            } else {
                "Fluid_Mixed_Beverages"
            })?)
        }
    }
}

/// The Lua object of the item at index `saved` of the player's `saved_items` (worn and hand indexes point there): the
/// same object getItems lists (`inventory.items` is `saved_items` without the uncreatable ones).
pub fn saved_item_object(p: &Rc<IsoPlayerObject>, saved: usize) -> Result<Object, Fail> {
    let index = {
        let player = p.player.borrow();
        let saved_items = &player.character.saved_items;
        if saved_items.get(saved).is_none_or(|o| o.is_none()) {
            return Ok(Object::Nil);
        }
        saved_items[..saved].iter().filter(|o| o.is_some()).count()
    };
    let l = items_list(p)?;
    let o = l.0.borrow().get(index).cloned().ok_or_else(npe)?;
    Ok(o)
}

const WORN_ITEMS: &str = "zombie.characters.WornItems.WornItems";
const WORN_ITEM: &str = "zombie.characters.WornItems.WornItem";

/// zombie.characters.WornItems.WornItems as a Lua value.
pub enum WornItemsObject {
    Player(Weak<IsoPlayerObject>),
    /// The main-menu descriptor's clothing slots and the item visuals which drive its preview.
    Descriptor(MenuWornItems),
}

impl Userdata for WornItemsObject {
    fn class(&self) -> &'static JavaClass {
        class_named(WORN_ITEMS)
    }
    fn java_to_string(&self) -> String {
        format!("{WORN_ITEMS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The `index`-th WornItem of a player's wornItems (a new Lua object for each `get`; the original hands out the
/// list's own WornItem, which the inventory page only reads).
pub struct WornItemObject {
    pub owner: Weak<IsoPlayerObject>,
    pub index: usize,
}

impl Userdata for WornItemObject {
    fn class(&self) -> &'static JavaClass {
        class_named(WORN_ITEM)
    }
    fn java_to_string(&self) -> String {
        format!("{WORN_ITEM}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn worn_owner(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    let o = u
        .as_any()
        .downcast_ref::<WornItemsObject>()
        .ok_or_else(npe)?;
    match o {
        WornItemsObject::Player(owner) => owner.upgrade().ok_or_else(npe),
        WornItemsObject::Descriptor(_) => Err(npe()),
    }
}

type MenuWornItems = Rc<
    RefCell<
        Vec<(
            crate::zombie::scripting::objects::resource_location::ResourceLocation,
            Rc<super::exposed_boot::MenuClothingItemObject>,
        )>,
    >,
>;

fn menu_worn_items(cf: &FrameRef) -> Option<MenuWornItems> {
    let Object::Userdata(value) = cf.get(0) else {
        return None;
    };
    match value.as_any().downcast_ref::<WornItemsObject>()? {
        WornItemsObject::Descriptor(items) => Some(Rc::clone(items)),
        WornItemsObject::Player(_) => None,
    }
}

fn worn_items_method(name: &str) -> Option<Imp> {
    Some(match name {
        "size" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            if let Some(items) = menu_worn_items(cf) {
                return ret_int(cf, items.borrow().len() as i32);
            }
            let p = worn_owner(cf)?;
            let len = p.player.borrow().worn_items.len() as i32;
            ret_int(cf, len)
        },
        "isEmpty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            if let Some(items) = menu_worn_items(cf) {
                return ret_bool(cf, items.borrow().is_empty());
            }
            let p = worn_owner(cf)?;
            let empty = p.player.borrow().worn_items.is_empty();
            ret_bool(cf, empty)
        },
        // WornItems.get(int): `items.get(index)` (ArrayList's IndexOutOfBoundsException)
        "get" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            if menu_worn_items(cf).is_some() {
                return Err(
                    Throwable::runtime("not ported: WornItems.get on a menu descriptor").into(),
                );
            }
            let p = worn_owner(cf)?;
            let len = p.player.borrow().worn_items.len();
            match usize::try_from(i) {
                Ok(index) if index < len => ret(
                    cf,
                    Object::Userdata(Rc::new(WornItemObject {
                        owner: Rc::downgrade(&p),
                        index,
                    })),
                ),
                _ => Err(Throwable::Java {
                    class: "java.lang.IndexOutOfBoundsException",
                    message: Some(format!("Index {i} out of bounds for length {len}")),
                }
                .into()),
            }
        },
        // WornItems.contains(InventoryItem)
        "contains" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            if menu_worn_items(cf).is_some() {
                return Err(not_ported("WornItems.contains on a menu descriptor"));
            }
            let p = worn_owner(cf)?;
            let v = match cf.get(1) {
                Object::Userdata(u) => {
                    super::container_items::is_worn(&(p.clone() as Rc<dyn Userdata>), &u)?
                }
                _ => false,
            };
            ret_bool(cf, v)
        },
        // WornItems.getItemByIndex(int): the item of `items.get(index)` in range, else null
        "getItemByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            if menu_worn_items(cf).is_some() {
                return Err(Throwable::runtime(
                    "not ported: WornItems.getItemByIndex on a menu descriptor",
                )
                .into());
            }
            let p = worn_owner(cf)?;
            let saved = {
                let player = p.player.borrow();
                usize::try_from(i)
                    .ok()
                    .and_then(|i| player.worn_items.get(i))
                    .map(|(_, s)| *s)
            };
            match saved {
                Some(saved) => {
                    let item = saved_item_object(&p, saved)?;
                    ret(cf, item)
                }
                None => ret(cf, Object::Nil),
            }
        },
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let items = menu_worn_items(cf).ok_or_else(|| {
                Throwable::runtime("not ported: clearing player WornItems through this facade")
            })?;
            items.borrow_mut().clear();
            Ok(0)
        },
        "getItemVisuals" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            if menu_worn_items(cf).is_some_and(|items| items.borrow().is_empty()) {
                return Ok(0);
            }
            Err(
                Throwable::runtime("not ported: Lua WornItems.getItemVisuals on a populated list")
                    .into(),
            )
        },
        _ => return None,
    })
}

fn worn_item_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let o = u
                .as_any()
                .downcast_ref::<WornItemObject>()
                .ok_or_else(npe)?;
            let p = o.owner.upgrade().ok_or_else(npe)?;
            let saved = p
                .player
                .borrow()
                .worn_items
                .get(o.index)
                .map(|(_, i)| *i)
                .ok_or_else(npe)?;
            let item = saved_item_object(&p, saved)?;
            ret(cf, item)
        },
        // WornItem.getLocation: `location`
        "getLocation" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = super::exposed_methods::this::<WornItemObject>(cf)?;
            let o = u
                .as_any()
                .downcast_ref::<WornItemObject>()
                .ok_or_else(npe)?;
            let p = o.owner.upgrade().ok_or_else(npe)?;
            let location = p
                .player
                .borrow()
                .worn_items
                .get(o.index)
                .map(|(l, _)| l.clone())
                .ok_or_else(npe)?;
            ret(cf, super::exposed_boot::body_location_object(s, &location))
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    match (class, name) {
        // Key.setHighlightDoors(int player, InventoryItem): outlines the doors within 20 tiles the key opens.
        // PLACEHOLDER: nothing (the world scene does not draw the session's highlights)
        ("zombie.inventory.types.Key", "setHighlightDoors") => Some(|_, _, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 0)?;
            Ok(0)
        }),
        // ItemPickerJava.fillContainer(ItemContainer, IsoPlayer), for a container not explored yet: a corpse's (see
        // corpse_object). PLACEHOLDER: nothing for the others; the world scene rolls the loot of a chunk before it is
        // saved, and session_world reads it from there
        ("zombie.inventory.ItemPickerJava", "fillContainer") => Some(|s, _, cf, n| {
            want_args(n, false, 2)?;
            super::corpse_object::fill_container(s, &cf.get(0))?;
            Ok(0)
        }),
        _ => None,
    }
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == WORN_ITEMS {
        return worn_items_method(name);
    }
    if class == WORN_ITEM {
        return worn_item_method(name);
    }
    if class != INVENTORY_ITEM && !class.starts_with("zombie.inventory.types.") {
        return None;
    }
    let simple = class.rsplit('.').next().unwrap_or(class);
    let new = super::appliances::food_method(class, name)
        .or_else(|| super::item_uses::method(name))
        .or_else(|| super::item_wear::item_method(name))
        .or_else(|| super::evolved_recipe::item_method(simple, name))
        .or_else(|| super::item_garment::item_method(simple, name))
        .or_else(|| super::item_menu::item_method(simple, name))
        .or_else(|| super::item_weapon_parts::item_method(simple, name))
        .or_else(|| super::item_state::method(class, name))
        .or_else(|| super::item_tooltip::method(name))
        .or_else(|| super::transfer::item_method(name))
        .or_else(|| super::floor_items::item_method(name))
        .or_else(|| super::moveables::item_method(name))
        .or_else(|| super::crafting::item_method(name))
        .or_else(|| super::item_fields::item_method(class, name));
    if new.is_some() {
        return new;
    }
    Some(match name {
        "getFullType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_item(cf, |i, _| Ok(full_type(s, i)))?;
            ret_str(cf, Some(&t))
        },
        // InventoryItem.getType: the script name without the module
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_item(cf, |i, _| {
                let full = full_type(s, i);
                Ok(full.split_once('.').map_or(full.clone(), |(_, t)| t.into()))
            })?;
            ret_str(cf, Some(&t))
        },
        // GameEntity.getFluidContainer: the FluidContainer component (one object), null without one
        "getFluidContainer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let has = with_item(cf, |i, _| Ok(fluid_of(i).is_some()))?;
            let item = u.as_any().downcast_ref::<LoadedItemObject>();
            let v = if has {
                Object::Userdata(item.ok_or_else(npe)?.fluid_container(&u))
            } else {
                Object::Nil
            };
            ret(cf, v)
        },
        // InventoryItem.isBroken / isFavorite: `broken`, `favorite`
        "isBroken" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_item(cf, |i, _| Ok(i.broken.unwrap_or(false)))?;
            ret_bool(cf, b)
        },
        "isFavorite" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_item(cf, |i, _| Ok(i.favorite))?;
            ret_bool(cf, b)
        },
        // InventoryItem.IsLiterature: Literature's override is true
        "IsLiterature" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_item(cf, |i, _| Ok(i.item_type == ItemType::Literature))?;
            ret_bool(cf, b)
        },
        // InventoryItem.hasModData: `table != null && !table.isEmpty()`
        "hasModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_item(cf, |i, _| {
                Ok(i.table.as_ref().is_some_and(|t| !t.entries.is_empty()))
            })?;
            ret_bool(cf, b)
        },
        // InventoryItem.getModData: the same table while Lua holds it; `flush_mod_data` saves what it wrote
        "getModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            flush_mod_data(s)?;
            let u = item_arg(cf, 0)?;
            let live = s.state.item_mod_data.borrow();
            let held = live.iter().find(|(i, _)| Rc::ptr_eq(i, &u));
            if let Some((_, t)) = held {
                let t = t.clone();
                drop(live);
                return ret(cf, Object::Table(t));
            }
            drop(live);
            let t = with_item(cf, |i, _| {
                Ok(i.table.as_ref().map_or_else(
                    crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::new_ref,
                    |t| t.to_live(),
                ))
            })?;
            s.state.item_mod_data.borrow_mut().push((u, t.clone()));
            ret(cf, Object::Table(t))
        },
        // Literature.getSkillTrained / getMaxLevelTrained (`lvlSkillTrained + numLevelsTrained - 1`), the script's
        "getSkillTrained" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_script(s, cf, |_, i| {
                Ok(script_str(i, "skillTrained")
                    .unwrap_or_default()
                    .to_string())
            })?;
            ret_str(cf, Some(&t))
        },
        "getMaxLevelTrained" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script(s, cf, |_, i| {
                Ok(script_int(i, "lvlSkillTrained") + script_int(i, "numLevelsTrained") - 1)
            })?;
            ret_int(cf, v)
        },
        "getNumberOfPages" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_item(cf, |i, _| match &i.kind {
                ItemKind::Literature(l) => Ok(l.number_of_pages),
                _ => Err(not_ported(
                    "getNumberOfPages of an item that is no Literature",
                )),
            })?;
            ret_int(cf, v)
        },
        "getLearnedRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let l = super::container_items::with_script_and_all(s, &u, |i, script, _| {
                match &i.kind {
                    ItemKind::Literature(l) => {
                        Ok(super::item_tooltip::learned_recipes(i, l, script))
                    }
                    _ => Err(npe()),
                }
            })??;
            let list = |l: Vec<String>| {
                let l = l.iter().map(|r| Object::str(r)).collect();
                Object::Userdata(Rc::new(super::exposed_methods::ArrayListObject(
                    RefCell::new(l),
                )))
            };
            ret(cf, l.map_or(Object::Nil, list))
        },
        "hasBeenSeen" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            let b = super::container_items::with_script_and_all(
                s,
                &item_arg(cf, 0)?,
                |i, script, _| super::item_tooltip::has_been_played(s, i, script, &p, true),
            )??;
            ret_bool(cf, b)
        },
        "hasBeenHeard" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            let b = super::container_items::with_script_and_all(
                s,
                &item_arg(cf, 0)?,
                |i, script, _| super::item_tooltip::has_been_played(s, i, script, &p, false),
            )??;
            ret_bool(cf, b)
        },
        "isNoRecipes" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            ret_bool(
                cf,
                with_item(cf, |i, _| Ok(super::item_tooltip::is_no_recipes(i, &p)))?,
            )
        },
        "isUnwanted" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = super::timed_action::character_arg(cf, 1)?;
            ret_bool(
                cf,
                with_item(cf, |i, _| super::item_tooltip::is_unwanted(i, &p))?,
            )
        },
        // InventoryItem.isFavouriteRecipeInput. PLACEHOLDER: false (`usedInRecipes` is not kept)
        "isFavouriteRecipeInput" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_item(cf, |_, _| Ok(()))?;
            ret_bool(cf, false)
        },
        // Clothing.updateWetness. PLACEHOLDER: nothing (the world scene's own inventory dries the clothes)
        "updateWetness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(cf, |_, _| Ok(()))?;
            Ok(0)
        },
        // InventoryItem.getItemHeat / getInvHeat (`1 - itemHeat`) / getMeltingTime: the unsaved fields' defaults
        // (InventoryItem.update, which warms an item, does not run in the session)
        "getItemHeat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(cf, |_, _| Ok(()))?;
            ret_float(cf, 1.0)
        },
        "getInvHeat" | "getMeltingTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(cf, |_, _| Ok(()))?;
            ret_float(cf, 0.0)
        },
        // InventoryItem.getWorldItem: `worldItem`, null for an item in an inventory
        "getWorldItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let w = super::container_items::world_item(&item_arg(cf, 0)?)?;
            ret(cf, w.map_or(Object::Nil, |w| Object::Userdata(w)))
        },
        "getID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = with_item(cf, |i, _| Ok(i.id))?;
            ret_int(cf, id)
        },
        "getCategory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let c = category(u.class().name);
            ret_str(cf, Some(c))
        },
        // InventoryItem.isItemType: `this.itemType == itemType`
        "isItemType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = registry_arg(cf, 1, "zombie.scripting.objects.ItemType")?;
            let same = with_item(
                cf,
                |i, _| Ok(ItemType::from_script(id) == Some(i.item_type)),
            )?;
            ret_bool(cf, same)
        },
        // InventoryItem.hasTag(ItemTag): `scriptItem.hasTag(tag)` (the script's itemTags); the varargs overload is
        // NOT PORTED
        "hasTag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                // `itemTags.contains(null)`
                return ret_bool(cf, false);
            }
            let id = registry_arg(cf, 1, "zombie.scripting.objects.ItemTag")?;
            let has = with_item(cf, |i, _| item_has_tag(s, i, id))?;
            ret_bool(cf, has)
        },
        // InventoryItem.getAttachedSlot / getAttachedSlotType / getAttachedToModel and their setters: the fields
        "getAttachedSlot" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_item(cf, |i, _| Ok(i.attached_slot))?;
            ret_int(cf, v)
        },
        "getAttachedSlotType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_item(cf, |i, _| Ok(i.attached_slot_type.clone()))?;
            ret_str(cf, v.as_deref())
        },
        "getAttachedToModel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_item(cf, |i, _| Ok(i.attached_to_model.clone()))?;
            ret_str(cf, v.as_deref())
        },
        "setAttachedSlot" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_item_mut(cf, |i| i.attached_slot = v)?;
            Ok(0)
        },
        "setAttachedSlotType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::string_arg(cf, 1)?;
            with_item_mut(cf, |i| i.attached_slot_type = v)?;
            Ok(0)
        },
        "setAttachedToModel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::string_arg(cf, 1)?;
            with_item_mut(cf, |i| i.attached_to_model = v)?;
            Ok(0)
        },
        // InventoryItem.getAttachmentsProvided: the script's `attachmentsProvided` (Item.DoParam:
        // `val.split(";")`, the last such parameter; Item.InstanceItem hands the list over), null without one.
        // PLACEHOLDER in identity: a new list per call (the original shares the script's one list)
        "getAttachmentsProvided" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s.state.client.borrow().clone();
            let shared = client
                .as_ref()
                .and_then(|c| c.shared.get())
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let list = with_item(cf, |i, _| {
                let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
                Ok(script_complex(script, "attachmentsprovided").map(|v| {
                    crate::java::split_char(v, ';')
                        .into_iter()
                        .map(Object::str)
                        .collect::<Vec<_>>()
                }))
            })?;
            match list {
                Some(v) => ret(
                    cf,
                    Object::Userdata(Rc::new(ArrayListObject(RefCell::new(v)))),
                ),
                None => ret(cf, Object::Nil),
            }
        },
        // InventoryItem.getAttachmentReplacement: the script's `attachmentReplacement` (`val.trim()`)
        "getAttachmentReplacement" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s.state.client.borrow().clone();
            let shared = client
                .as_ref()
                .and_then(|c| c.shared.get())
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let v = with_item(cf, |i, _| {
                let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
                Ok(match script.get("attachmentReplacement") {
                    Some(Value::Str(v)) => v.clone(),
                    _ => None,
                })
            })?;
            ret_str(cf, v.as_deref())
        },
        // InventoryItem.getTex: getTexture (`texture`)
        "getTex" | "getTexture" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let class = u.class().name;
            let tex = with_item(cf, |i, _| texture(s, i, class))?;
            match tex {
                Some(t) => ret(cf, super::exposed_game::texture_object(s, &t)),
                None => ret(cf, Object::Nil),
            }
        },
        // InventoryItem.getTextureColorMask, getTextureFluidMask: what Item.InstanceItem set from the script
        "getTextureColorMask" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            icon_mask(s, cf, "iconColorMask")
        },
        "getTextureFluidMask" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            icon_mask(s, cf, "iconFluidMask")
        },
        // InventoryItem.getName() and getName(IsoPlayer): neither InventoryItem's nor Clothing's body reads the player
        "getName" => |s, _, cf, n| {
            if n != 1 && n != 2 {
                want_args(n, true, 0)?;
            }
            let v = with_item(cf, |i, _| item_name(s, i))?;
            ret_str(cf, Some(&v))
        },
        // InventoryItem.getDisplayName: `name`, which InstanceItem takes from the script; Moveable's is its getName()
        "getDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script(s, cf, |i, script| match i.kind {
                ItemKind::Moveable(_) | ItemKind::Radio(..) => item_name(s, i),
                _ => Ok(display_name(i, script)),
            })?;
            ret_str(cf, Some(&v))
        },
        // InventoryItem.setName: at most 256 characters
        "setName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = super::exposed_methods::string_arg_nn(cf, 1)?;
            let name: Vec<u16> = name.encode_utf16().take(256).collect();
            let u = item_arg(cf, 0)?;
            let place = super::item_place::item_of(&u)?.place();
            write_item(&place, |i| i.name = Some(String::from_utf16_lossy(&name)))?;
            Ok(0)
        },
        // InventoryItem.isHidden: `scriptItem.isHidden()` (the Hidden parameter)
        "isHidden" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let hidden = with_script(s, cf, |_, script| {
                Ok(matches!(script.get("hidden"), Some(Value::Bool(true))))
            })?;
            ret_bool(cf, hidden)
        },
        // InventoryItem.IsFood: false; Food's true
        "IsFood" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let food = with_item(cf, |i, _| Ok(i.item_type == ItemType::Food))?;
            ret_bool(cf, food)
        },
        // InventoryItem.getDisplayCategory: `displayCategory`, the script's DisplayCategory (InstanceItem)
        "getDisplayCategory" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_script(s, cf, |_, script| {
                Ok(match script.get("displayCategory") {
                    Some(Value::Str(c)) => c.clone(),
                    _ => None,
                })
            })?;
            ret_str(cf, c.as_deref())
        },
        // InventoryItem.getUnequippedWeight: getActualWeight + getContentsWeight
        "getUnequippedWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s
                .state
                .client
                .borrow()
                .clone()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let w = with_item(cf, |i, _| {
                super::exposed_player::unequipped_weight(&shared.scripts, i)
                    .map_err(|e| not_ported(&e))
            })?;
            ret_float(cf, w)
        },
        // InventoryItem.getActualWeight (and its Food and HandWeapon overrides)
        "getActualWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s
                .state
                .client
                .borrow()
                .clone()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let w = with_item(cf, |i, _| {
                super::exposed_player::actual_weight(&shared.scripts, i).map_err(|e| not_ported(&e))
            })?;
            ret_float(cf, w)
        },
        // InventoryItem.getWeight (and its Clothing, Food and HandWeapon overrides)
        "getWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let client = s
                .state
                .client
                .borrow()
                .clone()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let shared = client
                .shared
                .get()
                .ok_or_else(|| not_ported("ScriptManager"))?;
            let w = with_item(cf, |i, _| {
                super::exposed_player::weight(&shared.scripts, i).map_err(|e| not_ported(&e))
            })?;
            ret_float(cf, w)
        },
        // InventoryItem.getVisual / getClothingItem. PLACEHOLDER: null for a clothing or held item too (the visual and
        // getAlternateModelName's hand replacements are not Lua values yet), so a worn bag's button has no tint
        "getVisual" | "getClothingItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_item(cf, |_, _| Ok(()))?;
            ret(cf, Object::Nil)
        },
        // InventoryItem.getContainer: `container`, the one the item lies in (a bag's inner container is the bag item's)
        "getContainer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let o = u
                .as_any()
                .downcast_ref::<LoadedItemObject>()
                .ok_or_else(npe)?;
            let c = super::item_place::container_of(o)?;
            ret(cf, c.map_or(Object::Nil, Object::Userdata))
        },
        // InventoryContainer.getInventory: `container` (an InventoryContainer only: other classes have no such method)
        "getInventory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let o = u
                .as_any()
                .downcast_ref::<LoadedItemObject>()
                .ok_or_else(npe)?;
            let is_bag = with_item(cf, |i, _| Ok(matches!(i.kind, ItemKind::Container(_))))?;
            if !is_bag {
                return Err(not_ported(
                    "getInventory of an item that is not an InventoryContainer",
                ));
            }
            ret(cf, Object::Userdata(o.bag_container(&u)))
        },
        _ => return None,
    })
}

/// What Lua wrote in the `getModData` tables of items, into the items. A table Lua let go of leaves the list.
pub(super) fn flush_mod_data(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    let live = s.state.item_mod_data.borrow().clone();
    for (u, t) in &live {
        let now = super::exposed_global_objects::saved_table(t, None);
        let same = super::item_place::read_item(u, |i| {
            Ok(match &i.table {
                Some(old) => *old == now,
                None => now.entries.is_empty(),
            })
        });
        // an item that is gone (its container went with its chunk) keeps nothing
        if same.is_ok_and(|same| !same) {
            write_item(&super::item_place::item_of(u)?.place(), |i| {
                i.table = Some(now);
            })?;
        }
    }
    drop(live);
    s.state
        .item_mod_data
        .borrow_mut()
        .retain(|(_, t)| Rc::strong_count(t) > 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::inventory::inventory_item::ItemTemplate;
    use crate::zombie::inventory::types::InventoryContainerSave;

    fn item(full_type: &str, inside: Option<Vec<InventoryItem>>) -> InventoryItem {
        let t = ItemTemplate {
            full_type: full_type.into(),
            item_type: if inside.is_some() {
                ItemType::Container
            } else {
                ItemType::Normal
            },
            condition_max: 10,
            base_hunger: 0.0,
        };
        let mut i = InventoryItem::new(0, -1, t);
        if let Some(items) = inside {
            i.kind = ItemKind::Container(Box::new(InventoryContainerSave {
                weight_reduction: 0,
                container: ItemContainer {
                    items,
                    ..ItemContainer::default()
                },
            }));
        }
        i
    }

    #[test]
    fn paths_walk_into_bags() {
        // inventory: [Apple, Bag[Key, Pouch[Coin]]]
        let pouch = item("Base.Pouch", Some(vec![item("Base.Coin", None)]));
        let bag = item("Base.Bag", Some(vec![item("Base.Key", None), pouch]));
        let mut inv = vec![item("Base.Apple", None), bag];
        let at = |inv: &[InventoryItem], p: &[usize]| item_at(inv, p).map(|i| i.full_type.clone());
        assert_eq!(at(&inv, &[0]).as_deref(), Some("Base.Apple"));
        assert_eq!(at(&inv, &[1, 0]).as_deref(), Some("Base.Key"));
        assert_eq!(at(&inv, &[1, 1, 0]).as_deref(), Some("Base.Coin"));
        // through a non-bag, past the end, or the empty path: nothing
        assert_eq!(at(&inv, &[0, 0]), None);
        assert_eq!(at(&inv, &[1, 2]), None);
        assert_eq!(at(&inv, &[]), None);
        // the inner container of a bag at a path
        assert_eq!(
            bag_at_mut(&mut inv, &[1, 1]).map(|c| c.items.len()),
            Some(1)
        );
        assert_eq!(bag_at_mut(&mut inv, &[1]).map(|c| c.items.len()), Some(2));
        assert!(bag_at_mut(&mut inv, &[0]).is_none());
    }
}
