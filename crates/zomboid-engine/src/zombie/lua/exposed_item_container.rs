//! zombie.inventory.ItemContainer made from Lua (`ItemContainer.new`, the inventory page's floor container) as a Lua
//! value. A player's own inventory is `exposed_player::PlayerInventoryObject`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_methods::{
    bool_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, type_error, want_args,
    ArrayListObject,
};
use std::rc::Weak;

use super::exposed_inventory_item::{bag_at_mut, item_at, list_for, ItemLists, ItemsRoot, Place};
use super::exposed_player::{IsoPlayerObject, MapObjectObject, PlayerInventoryObject};
use super::exposer::{class_named, Fail, Imp};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

const ITEM_CONTAINER: &str = "zombie.inventory.ItemContainer";

/// An ItemContainer that no object owns: `sourceGrid` and `parent` null.
pub struct ContainerObject {
    pub c: RefCell<ItemContainer>,
    /// `items` as a Lua list: the Lua values of the items AddItem put here, in step with `c.items` (their copies)
    items: RefCell<Option<Rc<ArrayListObject>>>,
    /// `customTemperature`; not saved
    custom_temperature: std::cell::Cell<f32>,
    me: Weak<ContainerObject>,
}

impl ContainerObject {
    fn new(c: ItemContainer) -> Rc<ContainerObject> {
        Rc::new_cyclic(|me| ContainerObject {
            c: RefCell::new(c),
            items: RefCell::new(None),
            custom_temperature: Default::default(),
            me: me.clone(),
        })
    }
    /// `new ItemContainer("floor", null, null)`
    pub(super) fn floor() -> Rc<ContainerObject> {
        let mut c = fresh(-1);
        c.r#type = "floor".to_string();
        ContainerObject::new(c)
    }
    /// The container of a Lua value that is one.
    pub fn weak(u: &Rc<dyn Userdata>) -> Result<Weak<ContainerObject>, Fail> {
        let o = u.as_any().downcast_ref::<ContainerObject>();
        Ok(o.ok_or_else(npe)?.me.clone())
    }
}

impl Userdata for ContainerObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ITEM_CONTAINER)
    }
    /// ItemContainer.toString: `"ItemContainer:[type:" + getType() + ", parent:" + getParent() + "]"`
    fn java_to_string(&self) -> String {
        format!(
            "ItemContainer:[type:{}, parent:null]",
            self.c.borrow().r#type
        )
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

/// ItemContainer's field initialisers (`capacity = 50`, `type = "none"`) with `id`.
fn fresh(id: i32) -> ItemContainer {
    ItemContainer {
        id,
        r#type: "none".into(),
        capacity: 50,
        ..ItemContainer::default()
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != ITEM_CONTAINER || name != "new" {
        return None;
    }
    // ItemContainer() and ItemContainer(String containerName, IsoGridSquare square, IsoObject parent): `id = -1`,
    // the type, sourceGrid and parent (a fridge type also sets ageFactor/cookingFactor: NOT PORTED, nor a non-null
    // square or parent, nor the (int) and (int, String, IsoGridSquare, IsoObject) overloads)
    Some(|_, _, cf, n| {
        let mut c = fresh(-1);
        match n {
            0 => {}
            3 => {
                if !cf.get(1).is_nil() || !cf.get(2).is_nil() {
                    return Err(not_ported("ItemContainer.new with a square or a parent"));
                }
                let ty = string_arg(cf, 0)?;
                if ty.as_deref().is_some_and(is_fridge) {
                    return Err(not_ported(
                        "ItemContainer.new of a fridge (ageFactor, cookingFactor)",
                    ));
                }
                // a null name keeps `type` null: NOT PORTED (the port's type is a String)
                c.r#type = ty.ok_or_else(|| not_ported("ItemContainer.new with a null type"))?;
            }
            _ => return Err(not_ported("ItemContainer.new with these arguments")),
        }
        ret(cf, Object::Userdata(ContainerObject::new(c)))
    })
}

/// What ItemContainer's `parent` and `containingItem` are, as far as the methods below look.
#[derive(Clone, Copy)]
enum Owner {
    /// neither (a container made from Lua)
    None,
    /// `parent` is an IsoGameCharacter: its maxWeight
    Character(i32),
    /// `containingItem` is an InventoryContainer (a bag's inner container)
    Item,
}

/// A container of a map object (`IsoObject.container` or a secondary one) as a Lua value: a copy of the loaded one.
pub struct MapContainerObject {
    pub c: RefCell<ItemContainer>,
    pub lists: ItemLists,
    /// `parent`
    pub parent: Weak<MapObjectObject>,
    /// something may have changed it since the world scene got it last (`container_follow`)
    pub changed: std::cell::Cell<bool>,
    /// its `raw`s before those the world scene was sent, until a chunk file has the last one (`chunk_reread`)
    pub(super) older: RefCell<Vec<Vec<u8>>>,
    /// `customTemperature`; not saved
    custom_temperature: std::cell::Cell<f32>,
    /// `vehiclePart`
    pub vehicle_part: RefCell<Weak<super::vehicles::part::VehiclePartObject>>,
    me: Weak<MapContainerObject>,
}

/// `customTemperature` of a container a campfire can heat: a map object's, or one made from Lua
pub(super) fn custom_temperature(u: &Rc<dyn Userdata>) -> Option<&std::cell::Cell<f32>> {
    let of_map = u.as_any().downcast_ref::<MapContainerObject>();
    let of_lua = u.as_any().downcast_ref::<ContainerObject>();
    of_map
        .map(|c| &c.custom_temperature)
        .or(of_lua.map(|c| &c.custom_temperature))
}

impl MapContainerObject {
    /// Something may have changed it: its square is looked at (`container_follow`).
    pub(super) fn flag_changed(&self) {
        self.changed.set(true);
        if let Some(o) = self.parent.upgrade() {
            super::container_follow::touch(o.at);
        }
    }
    pub fn new(c: ItemContainer, parent: Weak<MapObjectObject>) -> Rc<MapContainerObject> {
        Rc::new_cyclic(|me| MapContainerObject {
            c: RefCell::new(c),
            lists: Default::default(),
            parent,
            changed: Default::default(),
            older: Default::default(),
            custom_temperature: Default::default(),
            vehicle_part: RefCell::new(Weak::new()),
            me: me.clone(),
        })
    }
}

impl Userdata for MapContainerObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ITEM_CONTAINER)
    }
    fn java_to_string(&self) -> String {
        let parent = self
            .parent
            .upgrade()
            .map_or("null".into(), |p| p.java_to_string());
        format!(
            "ItemContainer:[type:{}, parent:{parent}]",
            self.c.borrow().r#type
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The inner container of an item that is an InventoryContainer, as a Lua value.
pub struct BagContainerObject {
    /// the bag itself, `containingItem`: kept, so that the container's identity is the item's
    pub item: Rc<dyn Userdata>,
}

impl Userdata for BagContainerObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ITEM_CONTAINER)
    }
    /// ItemContainer.toString with the parent null (a bag in an inventory has no parent object)
    fn java_to_string(&self) -> String {
        let Ok(at) = super::item_place::item_of(&self.item).map(|o| o.place()) else {
            return "ItemContainer".into();
        };
        let ty = at
            .owner
            .read(|c, _| {
                Ok(match item_at(&c.items, &at.path) {
                    Some(InventoryItem {
                        kind: ItemKind::Container(b),
                        ..
                    }) => b.container.r#type.clone(),
                    _ => String::new(),
                })
            })
            .unwrap_or_default();
        format!("ItemContainer:[type:{ty}, parent:null]")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// ItemContainer.getCapacityWeight of a container whose parent is no character: getContentsWeight
pub(super) fn plain_capacity_weight(
    s: &Rc<super::exposer::JavaStatics>,
    u: &Rc<dyn Userdata>,
) -> Result<f32, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    with_container_of(u, |c, _| {
        super::exposed_player::container_contents_weight(&shared.scripts, c)
    })?
    .map_err(|e| not_ported(&e))
}

/// Runs `f` on the receiver's ItemContainer (a Lua-made one, a player's inventory or a bag's inner container) and
/// what owns it.
fn with_container<R>(
    cf: &FrameRef,
    f: impl FnOnce(&mut ItemContainer, Owner) -> R,
) -> Result<R, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    with_container_of(&u, f)
}

fn with_container_of<R>(
    u: &Rc<dyn Userdata>,
    f: impl FnOnce(&mut ItemContainer, Owner) -> R,
) -> Result<R, Fail> {
    if let Some(o) = u.as_any().downcast_ref::<ContainerObject>() {
        return Ok(f(&mut o.c.borrow_mut(), Owner::None));
    }
    if let Some(b) = u.as_any().downcast_ref::<BagContainerObject>() {
        let at = super::item_place::item_of(&b.item)?.place();
        return at
            .owner
            .write(|c| bag_at_mut(&mut c.items, &at.path).map(|c| f(c, Owner::Item)))?
            .ok_or_else(npe);
    }
    if let Some(m) = u.as_any().downcast_ref::<MapContainerObject>() {
        let mut c = m.c.borrow_mut();
        let before = (c.explored, c.has_been_looted);
        let r = f(&mut c, Owner::None);
        if before != (c.explored, c.has_been_looted) {
            m.flag_changed();
        }
        return Ok(r);
    }
    let inv = u
        .as_any()
        .downcast_ref::<PlayerInventoryObject>()
        .ok_or_else(|| type_error(ITEM_CONTAINER, &Object::Userdata(u.clone())))?;
    let owner = inv.owner.upgrade().ok_or_else(npe)?;
    let mut p = owner.player.borrow_mut();
    Ok(f(
        &mut p.character.inventory,
        Owner::Character(owner.max_weight.get()),
    ))
}

/// The player and the path (empty: the inventory itself) of a container whose items have Lua objects: the player's
/// inventory or a bag's inner container; `None` for one made from Lua.
/// The receiver as a container made from Lua (another container: NOT PORTED).
fn lua_made(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<ContainerObject>() => Ok(u),
        Object::Nil => Err(npe()),
        _ => Err(not_ported(
            "this ItemContainer method on a loaded container",
        )),
    }
}

/// The outermost container and the path in it of a container that owns its items; None for one made from Lua.
pub(super) fn loaded(u: &Rc<dyn Userdata>) -> Option<Place> {
    let root = |owner| {
        Some(Place {
            owner,
            path: Vec::new(),
        })
    };
    if let Some(inv) = u.as_any().downcast_ref::<PlayerInventoryObject>() {
        return root(ItemsRoot::Player(inv.owner.clone()));
    }
    if let Some(m) = u.as_any().downcast_ref::<MapContainerObject>() {
        return root(ItemsRoot::Map(m.me.clone()));
    }
    let b = u.as_any().downcast_ref::<BagContainerObject>()?;
    Some(super::item_place::item_of(&b.item).ok()?.place())
}

/// ItemContainer.items as its Lua list, for any container.
pub(super) fn items_of(u: &Rc<dyn Userdata>) -> Result<Rc<ArrayListObject>, Fail> {
    if let Some(o) = u.as_any().downcast_ref::<ContainerObject>() {
        return Ok(o
            .items
            .borrow_mut()
            .get_or_insert_with(Default::default)
            .clone());
    }
    let at = loaded(u).ok_or_else(|| type_error(ITEM_CONTAINER, &Object::Userdata(u.clone())))?;
    list_for(&at.owner, &at.path)
}

/// The `name` property of the sprite of the container's parent object (None without one).
fn parent_property(
    s: &super::exposer::JavaStatics,
    cf: &FrameRef,
    name: &str,
) -> Result<Option<String>, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    let parent = u
        .as_any()
        .downcast_ref::<MapContainerObject>()
        .and_then(|m| m.parent.upgrade());
    parent.map_or(Ok(None), |p| p.property(s, name))
}

fn container_sound(
    s: &super::exposer::JavaStatics,
    cf: &FrameRef,
    n: i32,
    name: &str,
) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    let v = parent_property(s, cf, name)?;
    ret_str(cf, v.as_deref())
}

/// ItemContainer.getCapacity: `min(capacity, 1000)` of a vehicle part (a quarter with someone on the seat),
/// `min(capacity, 50)` inside an item, else `min(capacity, 100)`.
fn get_capacity(u: &Rc<dyn Userdata>, c: &ItemContainer, owner: Owner) -> i32 {
    if let Some(p) = super::vehicles::exposed::container_part(u) {
        let shared = if p.is_occupied_seat() { 4 } else { 1 };
        return (c.capacity / shared).min(1000);
    }
    match owner {
        Owner::Item => c.capacity.min(50),
        _ => c.capacity.min(100),
    }
}

/// IsoGameCharacter.hasTrait of a player argument (`characterTraits.get`).
fn player_has_trait(u: &Rc<dyn Userdata>, id: &str) -> Result<bool, Fail> {
    let p = u
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(|| {
            not_ported("ItemContainer.getEffectiveCapacity of a non-player character")
        })?;
    let loc = ResourceLocation::of(id).map_err(|e| not_ported(&e))?;
    let has = p.player.borrow().character.traits.get(&loc);
    Ok(has)
}

/// zombie.inventory.ItemContainer.getEffectiveCapacity: getCapacity; with a character, unless the parent is a character
/// or a body or the type is "floor", Organized gives `(int) max(capacity * 1.3F, capacity + 1)`, else Disorganized
/// `(int) max(capacity * 0.7F, 1.0F)`
pub(super) fn effective_capacity(
    u: &Rc<dyn Userdata>,
    chr: Option<&Rc<dyn Userdata>>,
) -> Result<i32, Fail> {
    let (cap, plain) = with_container_of(u, |c, owner| {
        (
            get_capacity(u, c, owner),
            matches!(owner, Owner::Character(_)) || c.r#type == "floor",
        )
    })?;
    let Some(chr) = chr.filter(|_| !plain) else {
        return Ok(cap);
    };
    if player_has_trait(chr, "base:organized")? {
        return Ok((cap as f32 * 1.3f32).max((cap + 1) as f32) as i32);
    }
    if player_has_trait(chr, "base:disorganized")? {
        return Ok((cap as f32 * 0.7f32).max(1.0f32) as i32);
    }
    Ok(cap)
}

/// `parent` of a container of a map object.
pub(super) fn parent_object(u: &Rc<dyn Userdata>) -> Option<Rc<MapObjectObject>> {
    let m = u.as_any().downcast_ref::<MapContainerObject>()?;
    m.parent.upgrade()
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != ITEM_CONTAINER {
        return None;
    }
    if let Some(f) = super::appliances::container_method(name)
        .or_else(|| super::container_items::method(name))
        .or_else(|| super::container_search::method(name))
        .or_else(|| super::transfer::container_method(name))
    {
        return Some(f);
    }
    Some(match name {
        "setExplored" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_container(cf, |c, _| c.explored = b)?;
            Ok(0)
        },
        "isExplored" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_container(cf, |c, _| c.explored)?;
            ret_bool(cf, b)
        },
        "isOccupiedVehicleSeat" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let part = super::vehicles::exposed::container_part(&u);
            ret_bool(cf, part.is_some_and(|p| p.is_occupied_seat()))
        },
        "getType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let t = with_container(cf, |c, _| c.r#type.clone())?;
            ret_str(cf, Some(&t))
        },
        "getCapacity" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let v = with_container_of(&u, |c, o| get_capacity(&u, c, o))?;
            ret_int(cf, v)
        },
        "getEffectiveCapacity" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let chr = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(p) => Some(p),
                o => return Err(type_error("IsoGameCharacter", &o)),
            };
            let v = effective_capacity(&u, chr.as_ref())?;
            ret_int(cf, v)
        },
        // ItemContainer.getItems: `items`, one list per container (the player's inventory, a bag's inner container, an
        // empty Lua-made one)
        "getItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let l = items_of(&u)?;
            ret(cf, Object::Userdata(l))
        },
        // ItemContainer.getContainingItem: `containingItem`, the bag of a bag's inner container, else null
        "getContainingItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            with_container(cf, |_, _| ())?;
            let item = super::item_place::containing_item(&u)?;
            ret(cf, item.map_or(Object::Nil, Object::Userdata))
        },
        // ItemContainer.removeItemsFromProcessItems: `currentCell.addToProcessItemsRemove(items)` (and the item sounds
        // of a non-floor container): nothing here, the session's cell processes no items (the world scene does)
        "removeItemsFromProcessItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_container(cf, |_, _| ())?;
            Ok(0)
        },
        // ItemContainer.getOutermostContainer: this when no item contains it, else the outermost container of the one
        // holding that item (a bag's: up its path to the player's inventory)
        "getOutermostContainer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            with_container(cf, |_, _| ())?;
            let mut outer = u;
            while let Some(c) = super::item_place::outer_container(&outer)? {
                outer = c;
            }
            ret(cf, Object::Userdata(outer))
        },
        // ItemContainer.getParent: `parent`: the character for its inventory (IsoGameCharacter's constructor sets
        // it), the map object of its container (null once its chunk was replaced), null for a bag's inner container
        // and for the Lua-made ones (`new` takes only a null parent)
        "getParent" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            if let Some(inv) = u.as_any().downcast_ref::<PlayerInventoryObject>() {
                let owner = inv.owner.upgrade().ok_or_else(npe)?;
                return ret(cf, super::exposed_player::object(&owner));
            }
            if let Some(m) = u.as_any().downcast_ref::<MapContainerObject>() {
                return match m.parent.upgrade() {
                    Some(p) => ret(cf, Object::Userdata(p)),
                    None => ret(cf, Object::Nil),
                };
            }
            with_container(cf, |_, _| ())?;
            ret(cf, Object::Nil)
        },
        // ItemContainer.isEmpty: `items == null || items.isEmpty()`
        "isEmpty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let empty = with_container(cf, |c, _| c.items.is_empty())?;
            ret_bool(cf, empty)
        },
        // ItemContainer.isEmptyOrUnwanted: no item, or only unwanted ones. PLACEHOLDER: no item is unwanted (isUnwanted)
        "isEmptyOrUnwanted" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let empty = with_container(cf, |c, _| c.items.is_empty())?;
            ret_bool(cf, empty)
        },
        // ItemContainer.isInCharacterInventory(character): the character's inventory or a bag in it
        "isInCharacterInventory" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let mine = matches!(
                loaded(&u),
                Some(Place {
                    owner: ItemsRoot::Player(_),
                    ..
                })
            );
            ret_bool(cf, mine)
        },
        // ItemContainer.getDisplayType: the containing item's name (a bag: NOT PORTED, its type), else the parent's
        // sprite's `container` property, else the type
        "getDisplayType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ty = with_container(cf, |c, _| c.r#type.clone())?;
            let of_sprite = parent_property(s, cf, "container")?;
            ret_str(cf, Some(&of_sprite.unwrap_or(ty)))
        },
        // ItemContainer.getOpenSound / getCloseSound / getPutSound / getTakeSound: the field when set (NOT PORTED for a
        // bag: null), else the parent's sprite property
        "getOpenSound" => |s, _, cf, n| container_sound(s, cf, n, "ContainerOpenSound"),
        "getCloseSound" => |s, _, cf, n| container_sound(s, cf, n, "ContainerCloseSound"),
        "getPutSound" => |s, _, cf, n| container_sound(s, cf, n, "ContainerPutSound"),
        "getTakeSound" => |s, _, cf, n| container_sound(s, cf, n, "ContainerTakeSound"),
        // ItemContainer.getCustomName: the parent's mod data `<type>_customContainerName`
        "getCustomName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let key = with_container(cf, |c, _| format!("{}_customContainerName", c.r#type))?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let name = match u.as_any().downcast_ref::<MapContainerObject>() {
                Some(m) => match m.parent.upgrade() {
                    Some(p) => p.mod_data_string(s, &key)?,
                    None => None,
                },
                None => None,
            };
            ret_str(cf, name.as_deref())
        },
        // ItemContainer.isLockedToCharacter: `getParent() instanceof IsoThumpable` and its lock. PLACEHOLDER: false for a
        // thumpable's container too
        "isLockedToCharacter" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            with_container(cf, |_, _| ())?;
            ret_bool(cf, false)
        },
        // ItemContainer.clear: `items.clear()`, `dirty` and `drawDirty` true (a Lua-made container; a loaded one's NOT
        // PORTED: its Lua item lists would go stale)
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = lua_made(cf)?;
            let o = u
                .as_any()
                .downcast_ref::<ContainerObject>()
                .ok_or_else(npe)?;
            let mut c = o.c.borrow_mut();
            c.items.clear();
            c.draw_clean = false;
            if let Some(l) = o.items.borrow().as_ref() {
                l.0.borrow_mut().clear();
            }
            Ok(0)
        },
        // ItemContainer.setDrawDirty / isDrawDirty: `drawDirty`
        "setDrawDirty" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = bool_arg(cf, 1)?;
            with_container(cf, |c, _| c.draw_clean = !b)?;
            Ok(0)
        },
        "isDrawDirty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = with_container(cf, |c, _| !c.draw_clean)?;
            ret_bool(cf, b)
        },
        // ItemContainer.getMaxWeight: the parent character's getMaxWeight, else getCapacity
        "getMaxWeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let v = with_container_of(&u, |c, owner| match owner {
                Owner::Character(w) => w,
                _ => get_capacity(&u, c, owner),
            })?;
            ret_float(cf, v as f32)
        },
        // ItemContainer.isPowered: `parent != null && parent.getObjectIndex() != -1 && parent.checkObjectPowered()`
        "isPowered" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let b = match parent_object(&u) {
                Some(p) => super::object_power::check_object_powered(s, &p)?,
                None => false,
            };
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

/// zombie.inventory.ItemContainer.isFridge of a container without a parent: its type is ContainerType.FRIDGE's
/// (`base:fridge`, the registry location) or "fridge", and not a freezer's (`base:freezer` or "freezer").
fn is_fridge(ty: &str) -> bool {
    ty != "none"
        && !matches!(ty, "base:freezer" | "freezer")
        && matches!(ty, "base:fridge" | "fridge")
}
