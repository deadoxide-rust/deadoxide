//! Moving the Lua session's items between containers: zombie.inventory.ItemContainer.AddItem(InventoryItem) and its
//! removals, and the hand slots an item leaves. An item keeps its Lua value (`LoadedItemObject`) wherever it goes;
//! what moves is the saved item and the places (`Place`) of the values that stood next to it or in it.
//! NOT MODELLED here: the processed items (addToProcessItems, OnAddedToContainer, OnBeforeRemoveFromContainer), the
//! map's DirtySlice and flagForHotSave, and `checkClothing` of a body's or a mannequin's container.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::exposed_inventory_item::{
    bag_at_mut, item_at, item_object, list_for, saved_item_object, ItemLists, ItemsRoot,
    LoadedItemObject, Place,
};
use super::exposed_item_container::{items_of, loaded, BagContainerObject, ContainerObject};
use super::exposed_methods::npe;
use super::exposed_player::{IsoPlayerObject, PlayerInventoryObject};
use super::exposer::{Fail, JavaStatics};
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::characters::iso_player::IsoPlayer;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// The home of an item that no container owns: `c.items[0]`.
/// shortcut: a dropped bag whose items were handed to Lua keeps itself alive (its lists hold values that hold it);
/// give the inner values a Weak home if that ever shows in memory.
pub struct LooseItem {
    pub c: RefCell<ItemContainer>,
    /// the lists of the bags in it, by path (the item itself is at `[0]`)
    pub lists: ItemLists,
    top: RefCell<Weak<dyn Userdata>>,
}

impl LooseItem {
    /// The Lua value of the item itself (`root` is this home).
    pub(super) fn object(&self, root: &ItemsRoot) -> Result<Object, Fail> {
        if let Some(o) = self.top.borrow().upgrade() {
            return Ok(Object::Userdata(o));
        }
        let t = self.c.borrow().items.first().ok_or_else(npe)?.item_type;
        let o: Rc<dyn Userdata> = Rc::new(LoadedItemObject::new(root.clone(), vec![0], t)?);
        *self.top.borrow_mut() = Rc::downgrade(&o);
        Ok(Object::Userdata(o))
    }
}

/// The Lua value of an item that lies in no container.
pub fn loose_item(item: InventoryItem) -> Result<Rc<dyn Userdata>, Fail> {
    let home = new_home(item, Default::default());
    match home.object(&ItemsRoot::Loose(home.clone()))? {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

fn new_home(item: InventoryItem, lists: ItemLists) -> Rc<LooseItem> {
    Rc::new(LooseItem {
        c: RefCell::new(ItemContainer {
            items: vec![item],
            ..ItemContainer::default()
        }),
        lists,
        top: RefCell::new(Weak::<LoadedItemObject>::new()),
    })
}

pub(super) fn not_ported(what: &str) -> Fail {
    Fail::Lua(Throwable::Java {
        class: "java.lang.RuntimeException",
        message: Some(format!("not ported: {what}")),
    })
}

pub(super) fn item_of(u: &Rc<dyn Userdata>) -> Result<&LoadedItemObject, Fail> {
    u.as_any()
        .downcast_ref::<LoadedItemObject>()
        .ok_or_else(npe)
}

/// Runs `f` on the item of a Lua value.
pub(super) fn read_item<R>(
    u: &Rc<dyn Userdata>,
    f: impl FnOnce(&InventoryItem) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let at = item_of(u)?.place();
    at.owner
        .read(|c, _| f(item_at(&c.items, &at.path).ok_or_else(npe)?))
}

/// InventoryItem.container: null for an item in none.
pub(super) fn container_of(o: &LoadedItemObject) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    if o.no_container.get() {
        return Ok(None);
    }
    if let Some(c) = o.listed.borrow().as_ref().and_then(Weak::upgrade) {
        return Ok(Some(c));
    }
    let at = o.place();
    let (_, parent) = at.path.split_last().ok_or_else(npe)?;
    if parent.is_empty() {
        return at.owner.container();
    }
    let Object::Userdata(bag) = item_object(&at.owner, parent)? else {
        return Err(npe());
    };
    Ok(Some(item_of(&bag)?.bag_container(&bag)))
}

/// ItemContainer.containingItem: the bag of an inner container.
pub(super) fn containing_item(c: &Rc<dyn Userdata>) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    let b = c.as_any().downcast_ref::<BagContainerObject>();
    Ok(b.map(|b| b.item.clone()))
}

/// `containingItem.getContainer()`: the container a bag's inner container lies in.
pub(super) fn outer_container(c: &Rc<dyn Userdata>) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match containing_item(c)? {
        Some(bag) => container_of(item_of(&bag)?),
        None => Ok(None),
    }
}

/// zombie.inventory.ItemContainer.getCharacter: the character whose inventory the container is or lies in, up to 16
/// containers out.
pub(super) fn character_of(c: &Rc<dyn Userdata>) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let mut container = c.clone();
    for _ in 0..16 {
        if let Some(inv) = container.as_any().downcast_ref::<PlayerInventoryObject>() {
            return Ok(inv.owner.upgrade());
        }
        match outer_container(&container)? {
            Some(outer) => container = outer,
            None => break,
        }
    }
    Ok(None)
}

/// Runs `f` on the ItemContainer of a Lua value.
pub(super) fn write_container<R>(
    c: &Rc<dyn Userdata>,
    f: impl FnOnce(&mut ItemContainer) -> R,
) -> Result<R, Fail> {
    if let Some(o) = c.as_any().downcast_ref::<ContainerObject>() {
        return Ok(f(&mut o.c.borrow_mut()));
    }
    let at = loaded(c).ok_or_else(npe)?;
    at.owner
        .write(|root| {
            if at.path.is_empty() {
                Some(f(root))
            } else {
                bag_at_mut(&mut root.items, &at.path).map(f)
            }
        })?
        .ok_or_else(npe)
}

pub(super) fn id_of(u: &Rc<dyn Userdata>) -> Result<i32, Fail> {
    read_item(u, |i| Ok(i.id))
}

/// The items of a container as their Lua values.
pub(super) fn values_of(c: &Rc<dyn Userdata>) -> Result<Vec<Rc<dyn Userdata>>, Fail> {
    Ok(items_of(c)?
        .0
        .borrow()
        .iter()
        .filter_map(|o| match o {
            Object::Userdata(u) => Some(u.clone()),
            _ => None,
        })
        .collect())
}

fn position(c: &Rc<dyn Userdata>, item: &Rc<dyn Userdata>) -> Result<Option<usize>, Fail> {
    Ok(values_of(c)?.iter().position(|u| Rc::ptr_eq(u, item)))
}

/// `saved_items` in step with `inventory.items`: the entries of items that could not be created go, and the hand and
/// worn indexes follow.
pub(super) fn compact_saved(p: &mut IsoPlayer) {
    let c = &mut p.character;
    if c.saved_items.iter().any(Option::is_none) {
        let mut next = 0;
        let to: Vec<Option<usize>> = c
            .saved_items
            .iter()
            .map(|o| {
                o.as_ref().map(|_| {
                    next += 1;
                    next - 1
                })
            })
            .collect();
        let at = |i: usize| to.get(i).copied().flatten();
        c.left_hand = c.left_hand.and_then(at);
        c.right_hand = c.right_hand.and_then(at);
        p.worn_items.retain_mut(|(_, i)| match at(*i) {
            Some(new) => {
                *i = new;
                true
            }
            None => false,
        });
        c.saved_items.retain(Option::is_some);
    }
}

/// What the character still holds or wears of what left its inventory: the original keeps the reference
/// (DoRemoveItem and AddItem do not empty the slots), the indexes of `hands` and `worn_items` cannot.
#[derive(Default)]
pub(super) struct AwayItems {
    /// `primaryHandItem`, `secondaryHandItem`
    pub hands: [Option<Rc<dyn Userdata>>; 2],
    pub worn: Vec<(ResourceLocation, Rc<dyn Userdata>)>,
}

impl AwayItems {
    pub fn is_worn(&self, item: &Rc<dyn Userdata>) -> bool {
        self.worn.iter().any(|(_, i)| Rc::ptr_eq(i, item))
    }
    pub fn contains(&self, item: &Rc<dyn Userdata>) -> bool {
        let mut hands = self.hands.iter().flatten();
        hands.any(|i| Rc::ptr_eq(i, item)) || self.is_worn(item)
    }
}

/// `item`, at `index` of the player's inventory, leaves it: the hand and worn indexes after it move down, a slot that
/// has it keeps it in `away`.
fn forget_saved(owner: &IsoPlayerObject, item: &Rc<dyn Userdata>, index: usize) {
    let p = &mut *owner.player.borrow_mut();
    let away = &mut *owner.away.borrow_mut();
    compact_saved(p);
    let c = &mut p.character;
    for (slot, kept) in [&mut c.left_hand, &mut c.right_hand]
        .into_iter()
        .zip(&mut away.hands)
    {
        if *slot == Some(index) {
            *slot = None;
            *kept = Some(item.clone());
        }
    }
    p.worn_items.retain(|(location, i)| {
        if *i == index {
            away.worn.push((location.clone(), item.clone()));
        }
        *i != index
    });
    c.saved_items.remove(index);
    let down = |i: &mut usize| *i -= usize::from(*i > index);
    c.left_hand.iter_mut().for_each(down);
    c.right_hand.iter_mut().for_each(down);
    p.worn_items.iter_mut().for_each(|(_, i)| down(i));
}

/// The values of the lists at and below `prefix` stand where their list and index say.
fn place_again(root: &ItemsRoot, prefix: &[usize]) -> Result<(), Fail> {
    root.lists(|ls| {
        for (path, list) in ls.borrow().iter().filter(|(p, _)| p.starts_with(prefix)) {
            for (i, o) in list.0.borrow().iter().enumerate() {
                if let Object::Userdata(u) = o {
                    if let Some(o) = u.as_any().downcast_ref::<LoadedItemObject>() {
                        let mut path = path.clone();
                        path.push(i);
                        o.set_place(Place {
                            owner: root.clone(),
                            path,
                        });
                    }
                }
            }
        }
    })
}

/// The item leaves the container that owns it and holds itself.
fn detach(item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    let o = item_of(item)?;
    let at = o.place();
    let (&index, parent) = at.path.split_last().ok_or_else(npe)?;
    if parent.is_empty() {
        match &at.owner {
            ItemsRoot::Loose(_) => return Ok(()),
            ItemsRoot::Player(p) => {
                let p = p.upgrade().ok_or_else(npe)?;
                forget_saved(&p, item, index);
            }
            ItemsRoot::Map(_) => {}
        }
    }
    let taken = at
        .owner
        .write(|root| {
            let c = if parent.is_empty() {
                Some(root)
            } else {
                bag_at_mut(&mut root.items, parent)
            }?;
            (index < c.items.len()).then(|| c.items.remove(index))
        })?
        .ok_or_else(npe)?;
    // the lists of the bags after it move down one, the ones in it go along
    let inside = at.owner.lists(|ls| {
        let mut inside = std::collections::HashMap::new();
        let mut ls = ls.borrow_mut();
        if let Some(l) = ls.get(parent) {
            l.0.borrow_mut().remove(index);
        }
        for (mut path, list) in std::mem::take(&mut *ls) {
            let depth = parent.len();
            match path.get(depth).copied() {
                Some(i) if path.starts_with(parent) && i == index => {
                    path.splice(..=depth, [0]);
                    inside.insert(path, list);
                    continue;
                }
                Some(i) if path.starts_with(parent) && i > index => path[depth] -= 1,
                _ => {}
            }
            ls.insert(path, list);
        }
        inside
    })?;
    place_again(&at.owner, parent)?;
    let home = new_home(taken, RefCell::new(inside));
    *home.top.borrow_mut() = Rc::downgrade(item);
    let root = ItemsRoot::Loose(home);
    place_again(&root, &[])?;
    o.set_place(Place {
        owner: root,
        path: vec![0],
    });
    Ok(())
}

/// The loose item goes to the end of a container that owns its items.
fn attach(item: &Rc<dyn Userdata>, to: &Place) -> Result<(), Fail> {
    let o = item_of(item)?;
    let ItemsRoot::Loose(home) = o.place().owner else {
        return Err(npe());
    };
    // made before the item is in, so that it lists the values of the others
    let list = list_for(&to.owner, &to.path)?;
    let taken = home.c.borrow_mut().items.pop().ok_or_else(npe)?;
    if let (ItemsRoot::Player(p), true) = (&to.owner, to.path.is_empty()) {
        let p = p.upgrade().ok_or_else(npe)?;
        let mut p = p.player.borrow_mut();
        compact_saved(&mut p);
        p.character.saved_items.push(Some(taken.clone()));
    }
    let index = to
        .owner
        .write(|root| {
            let c = if to.path.is_empty() {
                Some(root)
            } else {
                bag_at_mut(&mut root.items, &to.path)
            }?;
            c.items.push(taken);
            Some(c.items.len() - 1)
        })?
        .ok_or_else(npe)?;
    list.0.borrow_mut().push(Object::Userdata(item.clone()));
    let inside = std::mem::take(&mut *home.lists.borrow_mut());
    to.owner.lists(|ls| {
        let mut ls = ls.borrow_mut();
        for (path, l) in inside {
            let mut new = to.path.clone();
            new.push(index);
            new.extend_from_slice(&path[1..]);
            ls.insert(new, l);
        }
    })?;
    place_again(&to.owner, &to.path)
}

/// What every way out of a container does: the item is no longer in `items` and its `container` is null.
fn take_out(c: &Rc<dyn Userdata>, index: usize, item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    if let Some(o) = c.as_any().downcast_ref::<ContainerObject>() {
        items_of(c)?.0.borrow_mut().remove(index);
        let mut own = o.c.borrow_mut();
        if index < own.items.len() {
            own.items.remove(index);
        }
        own.draw_clean = false;
        *item_of(item)?.listed.borrow_mut() = None;
        return Ok(());
    }
    detach(item)?;
    write_container(c, |c| c.draw_clean = false)
}

/// zombie.inventory.ItemContainer.Remove(InventoryItem): out of the hands of the character whose inventory it is, then
/// out of `items` when it is there.
pub(super) fn remove(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    c: &Rc<dyn Userdata>,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    if let Some(p) = character_of(c)? {
        remove_from_hands(s, thread, &p, item)?;
    }
    match position(c, item)? {
        Some(index) => take_out(c, index, item),
        None => Ok(()),
    }
}

/// zombie.inventory.ItemContainer.DoRemoveItem: out of `items`, the hands untouched. In the original `container` becomes
/// null for an item of another container too: NOT PORTED.
pub(super) fn do_remove_item(c: &Rc<dyn Userdata>, item: &Rc<dyn Userdata>) -> Result<(), Fail> {
    match position(c, item)? {
        Some(index) => take_out(c, index, item),
        // `items.remove` finds nothing, `container` is null all the same
        None => {
            let o = item_of(item)?;
            if container_of(o)?.is_some() {
                o.no_container.set(true);
            }
            Ok(())
        }
    }
}

/// zombie.inventory.ItemContainer.chainContainsContainingItem: the container or one it lies in is the item's own.
pub(super) fn chain_contains_containing_item(
    start: &Rc<dyn Userdata>,
    item_id: i32,
) -> Result<bool, Fail> {
    if item_id == -1 {
        return Ok(false);
    }
    let mut container = start.clone();
    loop {
        if write_container(&container, |c| c.id)? == item_id {
            return Ok(true);
        }
        let Some(outer) = containing_item(&container)? else {
            return Ok(false);
        };
        if id_of(&outer)? == item_id {
            return Ok(true);
        }
        match container_of(item_of(&outer)?)? {
            Some(c) => container = c,
            None => return Ok(false),
        }
    }
}

/// zombie.inventory.ItemContainer.AddItem(InventoryItem): null when the item holds this container, the item already
/// there with its id, else the item, taken out of the container it was in and put last in this one. A container made
/// from Lua only lists it: the item stays with the map object or by itself.
pub(super) fn add_item(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    c: &Rc<dyn Userdata>,
    item: &Rc<dyn Userdata>,
) -> Result<Object, Fail> {
    let id = id_of(item)?;
    if chain_contains_containing_item(c, id)? {
        return Ok(Object::Nil);
    }
    for u in values_of(c)? {
        if id_of(&u)? == id {
            return Ok(Object::Userdata(u));
        }
    }
    let o = item_of(item)?;
    if o.no_container.get() {
        // it would be in two lists
        return Err(not_ported(
            "ItemContainer.AddItem of an item left in a list without its container",
        ));
    }
    if let Some(from) = container_of(o)? {
        remove(s, thread, &from, item)?;
    }
    if c.as_any().is::<ContainerObject>() {
        let copy = read_item(item, |i| Ok(i.clone()))?;
        let list = items_of(c)?;
        write_container(c, |c| {
            c.items.push(copy);
            c.draw_clean = false;
        })?;
        list.0.borrow_mut().push(Object::Userdata(item.clone()));
        *o.listed.borrow_mut() = Some(ContainerObject::weak(c)?);
    } else {
        // `container` still names a floor list cleared since: the item is out of it already
        *o.listed.borrow_mut() = None;
        detach(item)?;
        attach(item, &loaded(c).ok_or_else(npe)?)?;
        write_container(c, |c| c.draw_clean = false)?;
        super::appliances::process_drainables(s, item)?;
    }
    Ok(Object::Userdata(item.clone()))
}

/// `primaryHandItem` or `secondaryHandItem`.
pub(super) fn hand(
    p: &Rc<IsoPlayerObject>,
    primary: bool,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    if let Some(item) = &p.away.borrow().hands[usize::from(!primary)] {
        return Ok(Some(item.clone()));
    }
    let saved = {
        let c = &p.player.borrow().character;
        if primary {
            c.left_hand
        } else {
            c.right_hand
        }
    };
    Ok(match saved {
        Some(saved) => match saved_item_object(p, saved)? {
            Object::Userdata(u) => Some(u),
            _ => None,
        },
        None => None,
    })
}

/// zombie.characters.IsoGameCharacter.setPrimaryHandItem / setSecondaryHandItem: for another item than the one held,
/// the hand, the event OnEquipPrimary / OnEquipSecondary and the variable `Weapon`. NOT PORTED: an animal, the
/// ballistics, the hand models; an item outside the character's own inventory is refused (the hand is an index).
pub(super) fn set_hand(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    primary: bool,
    item: Option<&Rc<dyn Userdata>>,
) -> Result<(), Fail> {
    let same = match (hand(p, primary)?, item) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(&a, b),
        _ => false,
    };
    if same {
        return Ok(());
    }
    let index = match item {
        Some(item) => {
            let at = item_of(item)?.place();
            match (&at.owner, at.path.as_slice()) {
                (ItemsRoot::Player(of), [i]) if of.ptr_eq(&Rc::downgrade(p)) => Some(*i),
                _ => {
                    return Err(not_ported(
                        "a hand item that is not in the character's inventory",
                    ))
                }
            }
        }
        None => None,
    };
    {
        let mut player = p.player.borrow_mut();
        compact_saved(&mut player);
        p.away.borrow_mut().hands[usize::from(!primary)] = None;
        let c = &mut player.character;
        if primary {
            c.left_hand = index;
        } else {
            c.right_hand = index;
        }
    }
    let event = if primary {
        "OnEquipPrimary"
    } else {
        "OnEquipSecondary"
    };
    let env = s.env()?;
    let args = [
        super::exposed_player::object(p),
        item.map_or(Object::Nil, |i| Object::Userdata(i.clone())),
    ];
    s.events.trigger_event(event, &env, thread, &args)?;
    super::timed_action::weapon_changed(s, p)
}

/// zombie.characters.IsoGameCharacter.removeFromHands: out of the hand or hands that hold it (always true).
pub(super) fn remove_from_hands(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    for primary in [true, false] {
        if hand(p, primary)?.is_some_and(|h| Rc::ptr_eq(&h, item)) {
            set_hand(s, thread, p, primary, None)?;
        }
    }
    Ok(())
}

/// Whether the item is an InventoryContainer.
pub(super) fn is_bag(u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    read_item(u, |i| Ok(matches!(i.kind, ItemKind::Container(_))))
}
