//! zombie.inventory.ItemContainer over the session's containers: adding and removing items, looking for one, and
//! whether one fits. The predicate searches are `container_search`, the moving itself `item_place`.
use std::rc::Rc;

use super::container_search::{compare_type, list_result, receiver, short_type, tag_arg};
use super::exposed_inventory_item::{ItemsRoot, LoadedItemObject};
use super::exposed_item_container::{effective_capacity, items_of, parent_object};
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, string_arg, type_error,
    want_args, ArrayListObject,
};
use super::exposed_player::{
    capacity_weight, floor_weight, script_of, unequipped_weight, IsoPlayerObject, MapObjectObject,
};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics};
use super::item_place::{
    add_item, character_of, container_of, containing_item, do_remove_item, hand, id_of, is_bag,
    item_of, not_ported, read_item, remove, values_of, write_container,
};
use super::item_uses::{current_uses, set_current_uses};
use super::vehicles::exposed::container_part;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_complex, script_float, script_str,
};
use crate::zombie::scripting::item::Item as ScriptItem;
use crate::zombie::scripting::script_manager::ScriptManager;

type Value = Rc<dyn Userdata>;

/// zombie.inventory.ItemContainer.getItemCountFromTypeRecurse(String, int, Set): the full type as it is written, bags
/// as they come, 16 deep, each container once.
fn count_from_type(
    c: &Value,
    ty: Option<&str>,
    depth: i32,
    visited: &mut Vec<Value>,
) -> Result<i32, Fail> {
    visited.push(c.clone());
    let mut count = 0;
    let items = items_of(c)?.0.borrow().clone();
    for o in &items {
        let Object::Userdata(u) = o else {
            return Err(npe());
        };
        if read_item(u, |i| Ok(ty == Some(i.full_type.as_str())))? {
            count += 1;
        }
        if depth < 16 && is_bag(u)? {
            let inner: Value = item_of(u)?.bag_container(u);
            if !visited.iter().any(|v| Rc::ptr_eq(v, &inner)) {
                count += count_from_type(&inner, ty, depth + 1, visited)?;
            }
        }
    }
    Ok(count)
}

/// An InventoryItem argument: null for nil.
fn item_or_nil(cf: &FrameRef, i: i32) -> Result<Option<Value>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<LoadedItemObject>() => Ok(Some(u)),
        o => Err(type_error("InventoryItem", &o)),
    }
}

/// An IsoGameCharacter argument: null for nil.
fn character_or_nil(cf: &FrameRef, i: i32) -> Result<Option<Value>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(Some(u)),
        o => Err(type_error("IsoGameCharacter", &o)),
    }
}

fn or_nil(o: Option<Value>) -> Object {
    o.map_or(Object::Nil, Object::Userdata)
}

pub(super) fn inner(bag: &Value) -> Result<Value, Fail> {
    Ok(item_of(bag)?.bag_container(bag))
}

fn broken(u: &Value) -> Result<bool, Fail> {
    read_item(u, |i| Ok(i.broken.unwrap_or(false)))
}

/// The item's script with the item.
fn with_script<R>(
    s: &Rc<JavaStatics>,
    u: &Value,
    f: impl FnOnce(&InventoryItem, &ScriptItem) -> R,
) -> Result<R, Fail> {
    with_script_and_all(s, u, |i, script, _| f(i, script))
}

pub(super) fn with_script_and_all<R>(
    s: &Rc<JavaStatics>,
    u: &Value,
    f: impl FnOnce(&InventoryItem, &ScriptItem, &ScriptManager) -> R,
) -> Result<R, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    read_item(u, |i| {
        let script = script_of(&shared.scripts, i).map_err(|e| not_ported(&e))?;
        Ok(f(i, script, &shared.scripts))
    })
}

/// ItemContainer.findItem with a condition: the first of the container's own items, then with `do_inv` of the bags'.
fn find(
    c: &Value,
    do_inv: bool,
    test: &dyn Fn(&InventoryItem) -> bool,
) -> Result<Option<Value>, Fail> {
    let items = values_of(c)?;
    for u in &items {
        if read_item(u, |i| Ok(test(i)))? {
            return Ok(Some(u.clone()));
        }
    }
    if do_inv {
        for u in items.iter() {
            if is_bag(u)? {
                if let Some(found) = find(&inner(u)?, true, test)? {
                    return Ok(Some(found));
                }
            }
        }
    }
    Ok(None)
}

/// ItemContainer.contains(InventoryItem, boolean): the item itself, with `do_inv` in the bags too.
fn holds(c: &Value, item: &Value, do_inv: bool) -> Result<bool, Fail> {
    let items = values_of(c)?;
    if items.iter().any(|u| Rc::ptr_eq(u, item)) {
        return Ok(true);
    }
    for u in items.iter().filter(|_| do_inv) {
        if is_bag(u)? && holds(&inner(u)?, item, true)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// zombie.inventory.ItemContainer.findItem(String, boolean, boolean): each type between slashes in turn; `Type:Food`,
/// `Type:Weapon` and `Type:AlarmClock` by class (a type naming AlarmClockClothing is caught by AlarmClock before its
/// own branch, as in the original); else by `compareType`, broken items only with `ignore_broken`.
fn find_type(
    c: &Value,
    ty: &str,
    do_inv: bool,
    ignore_broken: bool,
) -> Result<Option<Value>, Fail> {
    if ty.contains('/') {
        for variant in crate::java::split_char(ty, '/') {
            let variant = crate::java::trim(variant);
            if let Some(found) = find_type(c, variant, do_inv, ignore_broken)? {
                return Ok(Some(found));
            }
        }
        return Ok(None);
    }
    let whole = |i: &InventoryItem| ignore_broken || !i.broken.unwrap_or(false);
    if ty.contains("Type:") {
        let class = if ty.contains("Food") {
            ItemType::Food
        } else if ty.contains("Weapon") {
            return find(c, do_inv, &|i| i.item_type == ItemType::Weapon && whole(i));
        } else if ty.contains("AlarmClock") {
            ItemType::AlarmClock
        } else {
            return Ok(None);
        };
        return find(c, do_inv, &|i| i.item_type == class);
    }
    let ty = crate::java::trim(ty);
    find(c, do_inv, &|i| compare_type(ty, i) && whole(i))
}

/// zombie.inventory.ItemContainer.getItemFromType / getItemFromTag with all their parameters: the first own item that
/// matches and passes, then the bags'. A matching item that does not pass is not looked into.
fn item_from(
    c: &Value,
    matches: &dyn Fn(&Value) -> Result<bool, Fail>,
    chr: Option<&Value>,
    not_equipped: bool,
    skip_broken: bool,
    include_inv: bool,
) -> Result<Option<Value>, Fail> {
    let mut bags = Vec::new();
    for u in values_of(c)? {
        if matches(&u)? {
            let worn = match chr {
                Some(chr) if not_equipped => is_worn(chr, &u)?,
                _ => false,
            };
            if !worn && !(skip_broken && broken(&u)?) {
                return Ok(Some(u));
            }
        } else if include_inv && is_bag(&u)? {
            bags.push(u);
        }
    }
    for bag in bags {
        let found = item_from(&inner(&bag)?, matches, chr, not_equipped, skip_broken, true)?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// IsoGameCharacter.isEquippedClothing: `wornItems.contains(item)`.
pub(super) fn is_worn(chr: &Value, item: &Value) -> Result<bool, Fail> {
    let p = chr
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(npe)?;
    if p.away.borrow().is_worn(item) {
        return Ok(true);
    }
    let at = item_of(item)?.place();
    if !matches!(&at.owner, ItemsRoot::Player(of) if of.upgrade().is_some_and(|o| std::ptr::eq(&*o, p)))
        || at.path.len() != 1
    {
        return Ok(false);
    }
    let id = id_of(item)?;
    let player = p.player.borrow();
    let worn = player.worn_items.iter().any(|(_, i)| {
        let saved = player.character.saved_items.get(*i);
        saved.and_then(Option::as_ref).is_some_and(|i| i.id == id)
    });
    Ok(worn)
}

/// The arguments after the type or tag of getItemFromType / getItemFromTag.
fn from_args(cf: &FrameRef, n: i32) -> Result<(Option<Value>, bool, bool, bool), Fail> {
    if n == 4 {
        return Ok((None, false, bool_arg(cf, 2)?, bool_arg(cf, 3)?));
    }
    want_args(n, true, 5)?;
    Ok((
        character_or_nil(cf, 2)?,
        bool_arg(cf, 3)?,
        bool_arg(cf, 4)?,
        bool_arg(cf, 5)?,
    ))
}

/// ItemContainer.getItemById / getItemWithIDRecursiv: depth first, each bag right after itself.
fn item_by_id(c: &Value, id: i64) -> Result<Option<Value>, Fail> {
    for u in values_of(c)? {
        if i64::from(id_of(&u)?) == id {
            return Ok(Some(u));
        }
        if is_bag(&u)? {
            if let Some(found) = item_by_id(&inner(&u)?, id)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn item_with_id(c: &Value, id: i32) -> Result<Option<Value>, Fail> {
    for u in values_of(c)? {
        if id_of(&u)? == id {
            return Ok(Some(u));
        }
    }
    Ok(None)
}

/// ItemContainer.containsRecursive(InventoryItem): by identity, depth first.
fn contains_recursive(c: &Value, item: &Value) -> Result<bool, Fail> {
    for u in values_of(c)? {
        if Rc::ptr_eq(&u, item) || is_bag(&u)? && contains_recursive(&inner(&u)?, item)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// zombie.inventory.ItemContainer.isInCharacterInventory(IsoGameCharacter)
fn in_character_inventory(c: &Value, chr: &Value) -> Result<bool, Fail> {
    Ok(character_of(c)?.is_some_and(|p| {
        chr.as_any()
            .downcast_ref::<IsoPlayerObject>()
            .is_some_and(|chr| std::ptr::eq(&*p, chr))
    }))
}

/// InventoryItem.worldItem: the map object whose floor item it is.
pub(super) fn world_item(u: &Value) -> Result<Option<Rc<MapObjectObject>>, Fail> {
    let w = item_of(u)?.world_item.borrow();
    Ok(w.as_ref().and_then(std::rc::Weak::upgrade))
}

/// zombie.inventory.ItemContainer.getWorldItem: the containing bag's world item.
fn container_world_item(c: &Value) -> Result<Option<Rc<MapObjectObject>>, Fail> {
    match containing_item(c)? {
        Some(bag) => world_item(&bag),
        None => Ok(None),
    }
}

/// zombie.inventory.ItemContainer.floatingPointCorrection: two decimals, a half up.
pub(super) fn floating_point_correction(val: f32) -> f32 {
    let tmp = val * 100.0f32;
    let cut = tmp as i32;
    (if tmp - cut as f32 >= 0.5f32 {
        tmp + 1.0f32
    } else {
        tmp
    }) as i32 as f32
        / 100.0f32
}

/// zombie.inventory.ItemContainer.hasRoomFor(IsoGameCharacter, float, float). An empty seat with nobody on it
/// takes any one thing up to 50; a bag in a vehicle's container asks that container too.
fn has_room_for_weight(
    s: &Rc<JavaStatics>,
    c: &Value,
    chr: Option<&Value>,
    weight: f32,
    weight_added_to_floor: f32,
) -> Result<bool, Fail> {
    if container_part(c).is_some_and(|p| p.is_seat() && !p.is_occupied_seat())
        && values_of(c)?.is_empty()
        && floating_point_correction(weight) <= 50.0
    {
        return Ok(true);
    }
    if let Some(bag) = containing_item(c)? {
        let max = with_script(s, &bag, |_, script| script_float(script, "maxItemSize"))?;
        if max > 0.0 && weight > max {
            return Ok(false);
        }
    }
    if let Some(chr) = chr {
        if !in_character_inventory(c, chr)? {
            if let Some(w) = container_world_item(c)? {
                if floor_weight(s, w.at)? + weight_added_to_floor > 50.0f32 {
                    return Ok(false);
                }
            }
        }
    }
    if containing_item(c)?.is_some() {
        let outer = super::item_place::outer_container(c)?;
        if let Some(outer) = outer.filter(|o| container_part(o).is_some()) {
            if floating_point_correction(capacity_weight(s, &outer)? + weight)
                > effective_capacity(&outer, chr)? as f32
            {
                return Ok(false);
            }
        }
    }
    Ok(floating_point_correction(capacity_weight(s, c)?) + weight
        <= effective_capacity(c, chr)? as f32)
}

/// InventoryItem.getEquipParent: the character holding the item in a hand.
pub(super) fn equip_parent(u: &Value) -> Result<Option<Rc<IsoPlayerObject>>, Fail> {
    let ItemsRoot::Player(p) = item_of(u)?.place().owner else {
        return Ok(None);
    };
    let p = p.upgrade().ok_or_else(npe)?;
    for primary in [true, false] {
        if hand(&p, primary)?.is_some_and(|h| Rc::ptr_eq(&h, u)) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// zombie.inventory.ItemContainer.hasRoomFor(IsoGameCharacter, InventoryItem). NOT PORTED: a human corpse in the hands
/// of a character in a vehicle.
fn has_room_for_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    c: &Value,
    chr: Option<&Value>,
    item: Option<&Value>,
) -> Result<bool, Fail> {
    if let (Some(_), Some(item)) = (chr, item) {
        let mine = c
            .as_any()
            .is::<super::exposed_player::PlayerInventoryObject>();
        if mine
            && s.state.vehicles.player_vehicle.borrow().is_some()
            && super::container_search::item_has_tag(s, item, "base:heavyitem")?
        {
            return Ok(false);
        }
    }
    if !is_item_allowed(s, t, c, item)? {
        return Ok(false);
    }
    let item = item.ok_or_else(npe)?;
    let weight = item_weight(s, item)?;
    if let Some(p) = containing_item(c)?
        .map(|b| equip_parent(&b))
        .transpose()?
        .flatten()
    {
        let inv: Value = p.inventory.clone();
        if !values_of(&inv)?.iter().any(|u| Rc::ptr_eq(u, item)) {
            return Ok(chr.is_some()
                && floating_point_correction(capacity_weight(s, &inv)?) + weight
                    <= effective_capacity(&inv, chr)? as f32
                && has_room_for_weight(s, c, chr, weight, weight)?);
        }
    }
    let to_floor = match container_world_item(c)? {
        Some(w) if on_ground_at(item, w.at)? || inside_bag_at(item, w.at)? => 0.0,
        _ => weight,
    };
    has_room_for_weight(s, c, chr, weight, to_floor)
}

/// InventoryItem.isOnGroundOnSquare
pub(super) fn on_ground_at(item: &Value, at: (i32, i32, i32)) -> Result<bool, Fail> {
    Ok(world_item(item)?.is_some_and(|w| w.at == at))
}

/// InventoryItem.isInsideBagOnSquare: its outermost container is a bag on that square.
pub(super) fn inside_bag_at(item: &Value, at: (i32, i32, i32)) -> Result<bool, Fail> {
    Ok(match outermost_container(item)? {
        Some(c) => container_world_item(&c)?.is_some_and(|w| w.at == at),
        None => false,
    })
}

/// zombie.inventory.InventoryItem.getOutermostContainer: null for an item in none or on the floor, else out through the
/// bags up to one that is in no container or on the floor.
pub(super) fn outermost_container(item: &Value) -> Result<Option<Value>, Fail> {
    let is_floor = |c: &Value| write_container(c, |c| c.r#type == "floor");
    let Some(mut current) = container_of(item_of(item)?)? else {
        return Ok(None);
    };
    if is_floor(&current)? {
        return Ok(None);
    }
    for _ in 0..16 {
        match super::item_place::outer_container(&current)? {
            Some(outer) if !is_floor(&outer)? => current = outer,
            _ => break,
        }
    }
    Ok(Some(current))
}

fn item_weight(s: &Rc<JavaStatics>, item: &Value) -> Result<f32, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    read_item(item, |i| {
        unequipped_weight(&shared.scripts, i).map_err(|e| not_ported(&e))
    })
}

/// zombie.Lua.LuaManager.getFunctionObject: the function at a dotted name of the environment (the original keeps those
/// it found in a map; a missing one is only logged).
pub(super) fn function_object(s: &Rc<JavaStatics>, name: &str) -> Result<Option<Object>, Fail> {
    let mut table = s.env()?;
    let mut parts = name.split('.').peekable();
    while let Some(part) = parts.next() {
        let v = KahluaTableImpl::rawget(&table, &Object::str(part)).map_err(Fail::Lua)?;
        match v {
            Object::Table(t) if parts.peek().is_some() => table = t,
            f @ (Object::Function(_) | Object::Closure(_)) if parts.peek().is_none() => {
                return Ok(Some(f))
            }
            _ => return Ok(None),
        }
    }
    Ok(None)
}

fn is_machine(class: &str) -> bool {
    matches!(
        class.rsplit('.').next().unwrap_or_default(),
        "IsoClothingWasher" | "IsoClothingDryer" | "IsoCombinationWasherDryer"
    )
}

/// zombie.inventory.ItemContainer.isItemAllowed. `onlyAcceptCategory` and `acceptItemFunction` are the containing bag's
/// script's (Item.InstanceItem sets them; nothing sets another container's).
fn is_item_allowed(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    c: &Value,
    item: Option<&Value>,
) -> Result<bool, Fail> {
    let Some(item) = item else {
        return Ok(false);
    };
    let ty = write_container(c, |c| c.r#type.clone())?;
    let (item_type, is_corpse) = read_item(item, |i| {
        Ok((i.item_type, short_type(i).contains("Corpse")))
    })?;
    if item_type == ItemType::Animal && ty != "floor" {
        return Ok(false);
    }
    let parent = parent_object(c);
    let parent_class = parent.as_ref().map_or("", |p| p.class().name);
    if is_corpse && parent_class.ends_with(".IsoDeadBody") {
        return Ok(false);
    }
    if let Some(bag) = containing_item(c)? {
        let (category, function) = with_script(s, &bag, |_, script| {
            let get = |k| {
                script_str(script, k)
                    .filter(|v| !crate::java::trim(v).is_empty())
                    .map(str::to_string)
            };
            (get("onlyAcceptCategory"), get("acceptItemFunction"))
        })?;
        if let Some(category) = category {
            let own = super::exposed_inventory_item::category(item.class().name);
            if !category.eq_ignore_ascii_case(own) {
                return Ok(false);
            }
        }
        if let Some(f) = function {
            if let Some(f) = function_object(s, &f)? {
                let args = [Object::Userdata(c.clone()), Object::Userdata(item.clone())];
                let r = t.pcall_args(&f, &args).map_err(Fail::Lua)?;
                super::exposed_ui::report_failure(&r);
                let yes = matches!(
                    (r.first(), r.get(1)),
                    (Some(Object::Boolean(true)), Some(Object::Boolean(true)))
                );
                if !yes {
                    return Ok(false);
                }
            }
        }
    }
    let is_clothing = matches!(item_type, ItemType::Clothing | ItemType::AlarmClockClothing);
    if let Some(p) = &parent {
        if is_machine(parent_class) {
            return super::laundry::allows(s, p, c, None);
        }
    }
    match parent_class.rsplit('.').next().unwrap_or_default() {
        "IsoFeedingTrough" => {
            let feed = with_script(s, item, |_, script| {
                script_str(script, "animalFeedType").is_some_and(|v| !v.is_empty())
            })?;
            if item_type != ItemType::Food && !(feed && item_type == ItemType::Drainable) {
                return Ok(false);
            }
        }
        "IsoMannequin" => {
            let key = if is_clothing {
                "bodylocation"
            } else {
                "canbeequipped"
            };
            let worn = with_script(s, item, |_, script| script_complex(script, key).is_some())?;
            if !(worn && (is_clothing || is_bag(item)?)) {
                return Ok(false);
            }
        }
        _ => {}
    }
    let tagged = |tag: &str| with_script(s, item, |_, script| has_tag(script, tag));
    if ty == "clothingrack" && !is_clothing && !tagged("FitsClothingRack")? {
        return Ok(false);
    }
    if let Some(p) = &parent {
        if p.property(s, "CustomName")?.as_deref() == Some("Toaster") && !tagged("FitsToaster")? {
            return Ok(false);
        }
        let group = p.property(s, "GroupName")?;
        if matches!(group.as_deref(), Some("Coffee" | "Espresso")) && !tagged("CoffeeMaker")? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What Remove(String) and RemoveOneOf do with the item they find: one use less when it has more than one, else out of
/// the container (then true).
fn use_or_remove(s: &Rc<JavaStatics>, c: &Value, item: &Value) -> Result<bool, Fail> {
    let uses = read_item(item, |i| Ok(current_uses(i)))?;
    if uses <= 1 {
        do_remove_item(c, item)?;
        return Ok(true);
    }
    set_current_uses(s, item, uses - 1)?;
    Ok(false)
}

/// zombie.inventory.ItemContainer.RemoveOneOf(String, boolean): the item, or the bag it was taken from.
fn remove_one_of(
    s: &Rc<JavaStatics>,
    c: &Value,
    ty: &str,
    inside_inv: bool,
) -> Result<Option<Value>, Fail> {
    write_container(c, |c| c.draw_clean = false)?;
    let items = values_of(c)?;
    for u in &items {
        if read_item(u, |i| Ok(i.full_type == ty || short_type(i) == ty))? {
            use_or_remove(s, c, u)?;
            return Ok(Some(u.clone()));
        }
    }
    if inside_inv {
        for u in &items {
            if is_bag(u)? && remove_one_of(s, &inner(u)?, ty, true)?.is_some() {
                return Ok(Some(u.clone()));
            }
        }
    }
    Ok(None)
}

/// zombie.inventory.ItemContainer.getNumberOfItem(String, boolean, boolean)
fn number_of_item(
    s: &Rc<JavaStatics>,
    c: &Value,
    ty: &str,
    replace_on_deplete: bool,
    inside_inv: bool,
) -> Result<i32, Fail> {
    let mut result = 0;
    for u in values_of(c)? {
        if read_item(&u, |i| Ok(i.full_type == ty || short_type(i) == ty))? {
            result += 1;
        } else if inside_inv && is_bag(&u)? {
            result += number_of_item(s, &inner(&u)?, ty, false, false)?;
        } else if replace_on_deplete {
            let same = with_script(s, &u, |i, script| {
                i.item_type == ItemType::Drainable
                    && script_str(script, "replaceOnDeplete").is_some_and(|r| {
                        r == ty
                            || if r.contains('.') {
                                false
                            } else {
                                format!("{}.{r}", script.module) == ty
                            }
                    })
            })?;
            result += i32::from(same);
        }
    }
    Ok(result)
}

/// zombie.inventory.ItemContainer.haveThisKeyId: a key, or the key a key ring holds.
pub(super) fn have_this_key_id(
    s: &Rc<JavaStatics>,
    c: &Value,
    key_id: i32,
) -> Result<Option<Value>, Fail> {
    for u in values_of(c)? {
        let key = read_item(&u, |i| {
            Ok(matches!(i.kind, ItemKind::Key(_)).then_some(i.key_id))
        })?;
        if let Some(id) = key {
            if id == key_id {
                return Ok(Some(u));
            }
        } else if with_script(s, &u, |i, script| {
            short_type(i) == "KeyRing" || has_tag(script, "KeyRing")
        })? {
            if !is_bag(&u)? {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.ClassCastException",
                    message: None,
                }));
            }
            if let Some(found) = have_this_key_id(s, &inner(&u)?, key_id)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

/// Whether `getInventory().haveThisKeyId(keyId)` of the player finds a key.
pub(super) fn player_has_key(
    s: &Rc<JavaStatics>,
    p: &super::exposed_player::IsoPlayerObject,
    key_id: i32,
) -> Result<bool, Fail> {
    let c: Value = p.inventory.clone();
    Ok(have_this_key_id(s, &c, key_id)?.is_some())
}

pub(super) fn method(name: &str) -> Option<Imp> {
    Some(match name {
        // ItemContainer.contains: (InventoryItem) `items.contains(item)`; (String[, doInv[, ignoreBroken]]) findItem.
        // NOT PORTED: (InventoryItem, boolean)
        "contains" => |_, _, cf, n| {
            let c = receiver(cf)?;
            if let Object::Userdata(item) = cf.get(1) {
                if n != 3 {
                    want_args(n, true, 1)?;
                }
                let do_inv = n == 3 && bool_arg(cf, 2)?;
                return ret_bool(cf, holds(&c, &item, do_inv)?);
            }
            if !(2..=4).contains(&n) {
                want_args(n, true, 1)?;
            }
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let do_inv = n > 2 && bool_arg(cf, 2)?;
            let ignore_broken = n > 3 && bool_arg(cf, 3)?;
            let b = find_type(&c, &ty, do_inv, ignore_broken)?.is_some();
            ret_bool(cf, b)
        },
        "containsType" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let b = find_type(&receiver(cf)?, &ty, false, false)?.is_some();
            ret_bool(cf, b)
        },
        "containsTypeRecurse" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = super::container_search::type_arg(cf, 1)?.ok_or_else(npe)?;
            let b = find_type(&receiver(cf)?, &ty, true, false)?.is_some();
            ret_bool(cf, b)
        },
        // ItemContainer.containsWithModule(type[, withDeltaLeft]): "Module.Type", "Base" without a module; `withDeltaLeft`
        // leaves out a drainable with no uses
        "containsWithModule" => |_, _, cf, n| {
            let with_delta = n == 3 && bool_arg(cf, 2)?;
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let mut parts = ty.split('.');
            let (module, ty) = match (parts.next(), parts.next()) {
                (Some(module), Some(ty)) => (module, ty),
                _ => ("Base", ty.as_str()),
            };
            let ty = crate::java::trim(ty);
            let found = find(&receiver(cf)?, false, &|i| {
                short_type(i) == ty
                    && i.full_type.split('.').next() == Some(module)
                    && !(with_delta && i.item_type == ItemType::Drainable && i.uses <= 0)
            })?;
            ret_bool(cf, found.is_some())
        },
        "containsID" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = item_with_id(&receiver(cf)?, int_arg(cf, 1)?)?.is_some();
            ret_bool(cf, b)
        },
        "containsRecursive" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = match item_or_nil(cf, 1)? {
                Some(item) => contains_recursive(&receiver(cf)?, &item)?,
                None => false,
            };
            ret_bool(cf, b)
        },
        "getItemWithID" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = item_with_id(&receiver(cf)?, int_arg(cf, 1)?)?;
            ret(cf, or_nil(v))
        },
        // ItemContainer.getItemById(long) and getItemWithIDRecursiv(int): the same walk
        "getItemById" | "getItemWithIDRecursiv" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Number(id) = cf.get(1) else {
                return Err(type_error("long", &cf.get(1)));
            };
            let v = item_by_id(&receiver(cf)?, id as i64)?;
            ret(cf, or_nil(v))
        },
        // ItemContainer.getItemFromType: (type) is getFirstType; with (ignoreBroken, includeInv) or (chr, notEquipped,
        // ignoreBroken, includeInv) the part after the first dot is compared; `ignoreBroken` true skips broken items
        "getItemFromType" => |s, t, cf, n| {
            if n == 2 {
                let first = super::container_search::method("getFirstType").ok_or_else(npe)?;
                return first(s, t, cf, n);
            }
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let (chr, not_equipped, skip_broken, include_inv) = from_args(cf, n)?;
            let ty = ty.split('.').nth(1).unwrap_or(&ty).to_string();
            let same = |u: &Value| read_item(u, |i| Ok(i.full_type == ty || short_type(i) == ty));
            let v = item_from(
                &receiver(cf)?,
                &same,
                chr.as_ref(),
                not_equipped,
                skip_broken,
                include_inv,
            )?;
            ret(cf, or_nil(v))
        },
        "getItemFromTag" => |s, _, cf, n| {
            let tag = tag_arg(cf, 1)?;
            let (chr, not_equipped, skip_broken, include_inv) = from_args(cf, n)?;
            let same = |u: &Value| with_script(s, u, |_, script| has_tag(script, tag));
            let v = item_from(
                &receiver(cf)?,
                &same,
                chr.as_ref(),
                not_equipped,
                skip_broken,
                include_inv,
            )?;
            ret(cf, or_nil(v))
        },
        // ItemContainer.getItemsFromType(type[, includeInv]) and getItemsFromFullType: getAllType or its Recurse; a full
        // type without a dot gives an empty list
        "getItemsFromType" => |s, t, cf, n| items_from_type(s, t, cf, n),
        "getItemsFromFullType" => |s, t, cf, n| {
            if !string_arg(cf, 1)?.is_some_and(|ty| ty.contains('.')) {
                return ret(cf, list_result(Vec::new()));
            }
            items_from_type(s, t, cf, n)
        },
        // ItemContainer.FindAndReturn(type): getFirstType; (type, count): getSomeType. NOT PORTED: (type, ArrayList)
        "FindAndReturn" => |s, t, cf, n| {
            let name = match (n, cf.get(2)) {
                (2, _) => "getFirstType",
                (3, Object::Number(_)) => "getSomeType",
                _ => {
                    return Err(not_ported(
                        "ItemContainer.FindAndReturn with these arguments",
                    ))
                }
            };
            super::container_search::method(name).ok_or_else(npe)?(s, t, cf, n)
        },
        // ItemContainer.getItemCount(): `items.size()`; (type): getCountType; (type, doBags): that or its Recurse
        "getItemCount" => |s, t, cf, n| {
            if n == 1 {
                let len = items_of(&receiver(cf)?)?.0.borrow().len();
                return ret_int(cf, len as i32);
            }
            let name = if n == 3 && bool_arg(cf, 2)? {
                "getCountTypeRecurse"
            } else {
                "getCountType"
            };
            super::container_search::method(name).ok_or_else(npe)?(s, t, cf, n.min(2))
        },
        "getItemCountFromTypeRecurse" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let ty = string_arg(cf, 1)?;
            let v = count_from_type(&receiver(cf)?, ty.as_deref(), 0, &mut Vec::new())?;
            ret_int(cf, v)
        },
        // ItemContainer.getNumberOfItem(type[, includeReplaceOnDeplete[, insideInv]]). NOT PORTED: the container list
        "getNumberOfItem" => |s, _, cf, n| {
            if !(2..=4).contains(&n) {
                want_args(n, true, 1)?;
            }
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let replace = n > 2 && bool_arg(cf, 2)?;
            let inside = n > 3 && bool_arg(cf, 3)?;
            let v = number_of_item(s, &receiver(cf)?, &ty, replace, inside)?;
            ret_int(cf, v)
        },
        "haveThisKeyId" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = have_this_key_id(s, &receiver(cf)?, int_arg(cf, 1)?)?;
            ret(cf, or_nil(v))
        },
        // ItemContainer.AddItem(InventoryItem): see item_place. (String) makes an item: exposed_boot in the menu's
        // descriptor container, new_game_player in a loaded one. NOT PORTED: (String, float) in a loaded one
        // DoAddItem / DoAddItemBlind (InventoryItem): AddItem
        "AddItem" | "DoAddItem" | "DoAddItemBlind" => |s, t, cf, n| {
            if let Object::String(ty) = cf.get(1) {
                let c = receiver(cf)?;
                let menu = c.as_any().is::<super::exposed_boot::ItemContainerObject>();
                if n == 2 && !menu {
                    let ty = String::from_utf16_lossy(&ty);
                    let item = super::new_game_player::add_item_type(s, t, &c, &ty)?;
                    return ret(cf, item);
                }
                return super::exposed_boot::add_item_of_type(s, cf, n);
            }
            want_args(n, true, 1)?;
            let v = match item_or_nil(cf, 1)? {
                Some(item) => add_item(s, t, &receiver(cf)?, &item)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        // ItemContainer.AddItems(ArrayList<InventoryItem>): AddItem of each, the list back. NOT PORTED: (type, count)
        "AddItems" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = receiver(cf)?;
            let items = match cf.get(1) {
                Object::Userdata(u) => u
                    .as_any()
                    .downcast_ref::<ArrayListObject>()
                    .map(|l| l.0.borrow().clone()),
                _ => None,
            }
            .ok_or_else(|| not_ported("ItemContainer.AddItems with these arguments"))?;
            for o in items {
                if let Object::Userdata(item) = o {
                    add_item(s, t, &c, &item)?;
                }
            }
            ret(cf, cf.get(1))
        },
        // ItemContainer.Remove: (InventoryItem) see item_place; (String) the first item of that short type loses a use
        // or goes; (ItemType) the first of that class goes, and is returned
        "Remove" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = receiver(cf)?;
            match cf.get(1) {
                Object::String(ty) => {
                    let ty = String::from_utf16_lossy(&ty);
                    if let Some(u) = find(&c, false, &|i| short_type(i) == ty)? {
                        // the original clears `container` even when the item stays
                        if !use_or_remove(s, &c, &u)? {
                            item_of(&u)?.no_container.set(true);
                        }
                        write_container(&c, |c| c.draw_clean = false)?;
                    }
                    Ok(0)
                }
                Object::Userdata(u) if u.as_any().is::<JavaObject>() => {
                    let id = super::exposed_inventory_item::registry_arg(
                        cf,
                        1,
                        "zombie.scripting.objects.ItemType",
                    )?;
                    let ty = ItemType::from_script(id);
                    let found = find(&c, false, &|i| Some(i.item_type) == ty)?;
                    if let Some(u) = &found {
                        do_remove_item(&c, u)?;
                    }
                    ret(cf, or_nil(found))
                }
                _ => {
                    if let Some(item) = item_or_nil(cf, 1)? {
                        remove(s, t, &c, &item)?;
                    }
                    Ok(0)
                }
            }
        },
        // ItemContainer.getContainerPosition / setContainerPosition: `containerPosition`
        "getContainerPosition" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = write_container(&receiver(cf)?, |c| c.container_position.clone())?;
            super::exposed_methods::ret_str(cf, v.as_deref())
        },
        "setContainerPosition" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            write_container(&receiver(cf)?, |c| c.container_position = v)?;
            Ok(0)
        },
        // ItemContainer.getFreezerPosition: set on a freezer from its sprite's `FreezerPosition`
        // (createContainersFromSpriteProperties); no script calls the setter
        "getFreezerPosition" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let freezer = write_container(&receiver(cf)?, |c| c.r#type == "freezer")?;
            let v = match super::exposed_item_container::parent_object(&u).filter(|_| freezer) {
                Some(o) => super::exposed_doors::on(s, &o, |_, o, _, t| {
                    Ok(o.sprite.and_then(|r| {
                        let p = &t.sprites.sprite(r).properties;
                        p.get(&t.alias, "FreezerPosition").map(str::to_string)
                    }))
                })?,
                None => None,
            };
            super::exposed_methods::ret_str(cf, v.as_deref())
        },
        "DoRemoveItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let item = item_or_nil(cf, 1)?.ok_or_else(npe)?;
            do_remove_item(&receiver(cf)?, &item)?;
            Ok(0)
        },
        // ItemContainer.RemoveOneOf(String, boolean): the item; (String): in the bags too, nothing returned
        "RemoveOneOf" => |s, _, cf, n| {
            let c = receiver(cf)?;
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            if n == 2 {
                remove_one_of(s, &c, &ty, true)?;
                return Ok(0);
            }
            want_args(n, true, 2)?;
            let v = remove_one_of(s, &c, &ty, bool_arg(cf, 2)?)?;
            ret(cf, or_nil(v))
        },
        // ItemContainer.RemoveAll(type[, count]): the items taken out, in order
        "RemoveAll" => |_, _, cf, n| {
            let c = receiver(cf)?;
            let ty = string_arg(cf, 1)?.ok_or_else(npe)?;
            let items = values_of(&c)?;
            let count = if n == 2 {
                items.len() as i32
            } else {
                want_args(n, true, 2)?;
                int_arg(cf, 2)?
            };
            write_container(&c, |c| c.draw_clean = false)?;
            let mut out = Vec::new();
            for u in items {
                if read_item(&u, |i| Ok(i.full_type == ty || short_type(i) == ty))? {
                    do_remove_item(&c, &u)?;
                    out.push(Object::Userdata(u));
                    if out.len() as i64 >= i64::from(count) {
                        break;
                    }
                }
            }
            ret(cf, list_result(out))
        },
        "removeAllItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = receiver(cf)?;
            write_container(&c, |c| c.draw_clean = false)?;
            for u in values_of(&c)? {
                do_remove_item(&c, &u)?;
            }
            Ok(0)
        },
        "removeItemWithID" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let c = receiver(cf)?;
            let found = item_with_id(&c, int_arg(cf, 1)?)?;
            if let Some(u) = &found {
                remove(s, t, &c, u)?;
            }
            ret_bool(cf, found.is_some())
        },
        "removeItemWithIDRecurse" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let found = item_by_id(&receiver(cf)?, i64::from(int_arg(cf, 1)?))?;
            if let Some(u) = &found {
                let c = container_of(item_of(u)?)?.ok_or_else(npe)?;
                remove(s, t, &c, u)?;
            }
            ret_bool(cf, found.is_some())
        },
        "getContentsWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let mut total = 0.0f32;
            for u in values_of(&receiver(cf)?)? {
                total += item_weight(s, &u)?;
            }
            ret_float(cf, total)
        },
        "getFreeCapacity" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = free_capacity(s, cf)?;
            ret_float(cf, v)
        },
        "isFull" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = free_capacity(s, cf)?;
            ret_bool(cf, v <= 0.0)
        },
        // ItemContainer.hasRoomFor(chr, InventoryItem) and (chr, float[, weightAddedToFloor])
        "hasRoomFor" => |s, t, cf, n| {
            let c = receiver(cf)?;
            let chr = character_or_nil(cf, 1)?;
            let b = if let Object::Number(_) = cf.get(2) {
                let w = float_arg(cf, 2)?;
                let floor = if n == 4 {
                    float_arg(cf, 3)?
                } else {
                    want_args(n, true, 2)?;
                    w
                };
                has_room_for_weight(s, &c, chr.as_ref(), w, floor)?
            } else {
                want_args(n, true, 2)?;
                has_room_for_item(s, t, &c, chr.as_ref(), item_or_nil(cf, 2)?.as_ref())?
            };
            ret_bool(cf, b)
        },
        "isItemAllowed" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let b = is_item_allowed(s, t, &receiver(cf)?, item_or_nil(cf, 1)?.as_ref())?;
            ret_bool(cf, b)
        },
        // ItemContainer.isRemoveItemAllowed: `parent.isRemoveItemAllowedFromContainer`, true but for a running washer or
        // dryer
        "isRemoveItemAllowed" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let mut b = item_or_nil(cf, 1)?.is_some();
            if b {
                let c = receiver(cf)?;
                if let Some(p) = parent_object(&c).filter(|p| is_machine(p.class().name)) {
                    let empty = super::item_place::values_of(&c)?.is_empty();
                    b = super::laundry::allows(s, &p, &c, Some(empty))?;
                }
            }
            ret_bool(cf, b)
        },
        // ItemContainer.isInside(InventoryItem): the container is the item's, or lies in it further out
        "isInside" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let item = item_or_nil(cf, 1)?;
            let mut c = receiver(cf)?;
            let mut found = false;
            for _ in 0..16 {
                let Some(outer) = containing_item(&c)? else {
                    break;
                };
                if item.as_ref().is_some_and(|i| Rc::ptr_eq(i, &outer)) {
                    found = true;
                    break;
                }
                match container_of(item_of(&outer)?)? {
                    Some(next) => c = next,
                    None => break,
                }
            }
            ret_bool(cf, found)
        },
        // ItemContainer.getCharacter
        "getCharacter" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = character_of(&receiver(cf)?)?;
            ret(cf, p.map_or(Object::Nil, |p| Object::Userdata(p)))
        },
        "getWorldItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let w = container_world_item(&receiver(cf)?)?;
            ret(cf, w.map_or(Object::Nil, |w| Object::Userdata(w)))
        },
        "hasWorldItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let b = container_world_item(&receiver(cf)?)?.is_some();
            ret_bool(cf, b)
        },
        // ItemContainer.getSourceGrid: `sourceGrid`, the parent object's square. A container made from Lua without one, a
        // character's and a bag's have none
        "getSourceGrid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = receiver(cf)?;
            let sq = match parent_object(&c) {
                Some(p) => {
                    let (x, y, z) = p.at;
                    Object::Userdata(super::exposed_player::square_object(&s.state, x, y, z))
                }
                None => Object::Nil,
            };
            ret(cf, sq)
        },
        _ => return None,
    })
}

fn free_capacity(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<f32, Fail> {
    let c = receiver(cf)?;
    let chr = character_or_nil(cf, 1)?;
    free_capacity_of(s, &c, chr.as_ref())
}

/// zombie.inventory.ItemContainer.getFreeCapacity
pub(super) fn free_capacity_of(
    s: &Rc<JavaStatics>,
    c: &Rc<dyn Userdata>,
    chr: Option<&Rc<dyn Userdata>>,
) -> Result<f32, Fail> {
    let left =
        effective_capacity(c, chr)? as f32 - floating_point_correction(capacity_weight(s, c)?);
    Ok(left.max(0.0))
}

fn items_from_type(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> super::exposer::Ret {
    if n != 3 {
        want_args(n, true, 1)?;
    }
    let name = if n == 3 && bool_arg(cf, 2)? {
        "getAllTypeRecurse"
    } else {
        "getAllType"
    };
    super::container_search::method(name).ok_or_else(npe)?(s, t, cf, 2)
}

#[cfg(test)]
mod tests {
    #[test]
    fn weights_are_corrected_to_two_decimals() {
        // ItemContainer.floatingPointCorrection: the hundredths, a half up
        assert_eq!(super::floating_point_correction(1.004), 1.0);
        assert_eq!(super::floating_point_correction(1.006), 1.01);
        assert_eq!(super::floating_point_correction(12.3), 12.3);
    }
}
