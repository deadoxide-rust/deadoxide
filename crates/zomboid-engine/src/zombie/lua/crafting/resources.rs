//! zombie.entity.components.resources.ResourceItem and ResourceGroup: the slots of a drying rack and the items in them.
//! An item in a slot is in no container.
//!
//! NOT PORTED: the filters, the channels and the flags (no entity script of the game gives a drying rack any), the
//! debug rows of the tooltip.
use std::cell::Cell;
use std::rc::Rc;

use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::entity::components::component_save::{Groups, ResourceIo, ResourceSave};
use crate::zombie::inventory::compress_identical_items;
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::lua::exposed_game::item_object;
use crate::zombie::lua::exposed_inventory_item::item_arg;
use crate::zombie::lua::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, ud, want_args,
    ArrayListObject,
};
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::floor_items::{transmit_remove, with_factory};
use crate::zombie::lua::fluid_container::container_amount;
use crate::zombie::lua::item_place::{
    container_of, do_remove_item, item_of, loose_item, not_ported, read_item,
};
use crate::zombie::lua::item_uses::current_uses;
use crate::zombie::lua::object_tooltip::{tooltip, LayoutObject};
use crate::zombie::lua::sound_host::want_one_of;

use super::script_objects::{input_arg, input_info};
use super::{
    as_list, enum_field, enum_name, item_ops, java_class, list_arg, objects, own, position,
    script_index, values, Js, Value,
};

pub(super) const RESOURCE: &str = "zombie.entity.components.resources.Resource";
pub(super) const RESOURCE_ITEM: &str = "zombie.entity.components.resources.ResourceItem";
const GROUP: &str = "zombie.entity.components.resources.ResourceGroup";
pub(super) const TYPE: &str = "zombie.entity.components.resources.ResourceType";
const IO: &str = "zombie.entity.components.resources.ResourceIO";
pub(super) const CHANNEL: &str = "zombie.entity.components.resources.ResourceChannel";

/// zombie.entity.components.resources.ResourceItem
pub(super) struct ResourceItem {
    pub id: String,
    pub io: ResourceIo,
    pub locked: Cell<bool>,
    pub progress: Cell<f64>,
    pub capacity: f32,
    pub stack_any: bool,
    /// `storedItems`: Lua gets this very list
    pub items: Rc<ArrayListObject>,
    dirty: Cell<bool>,
    /// The `dirty` of its group
    group_dirty: Rc<Cell<bool>>,
    /// ResourceFlag.Temporary: its items stay where they are
    temporary: bool,
}
java_class!(ResourceItem, RESOURCE_ITEM);

pub(super) type Res = Rc<ResourceItem>;

/// zombie.entity.components.resources.ResourceGroup
pub(super) struct ResourceGroup {
    pub name: String,
    pub resources: Vec<Res>,
    pub dirty: Rc<Cell<bool>>,
}
java_class!(ResourceGroup, GROUP);

/// What `CompressIdenticalItems.save` writes of the items.
pub(super) fn items_bytes(s: &Js, items: &[Value]) -> Result<Vec<u8>, Fail> {
    let mut c = ItemContainer::default();
    for i in items {
        c.items.push(read_item(i, |i| Ok(i.clone()))?);
    }
    // an item that has no writer is left out, as in the containers
    with_factory(s, |f| c.save_identical_items(f, &mut Vec::new())).map(|(b, _)| b)
}

/// CompressIdenticalItems.load, without the items that no longer exist
pub(super) fn read_items(
    b: &mut ByteBuffer,
    f: &dyn crate::zombie::inventory::inventory_item::ItemFactory,
) -> Result<Vec<InventoryItem>, String> {
    let all = compress_identical_items::load(b, WORLD_VERSION, f)?;
    Ok(all.into_iter().flatten().collect())
}

impl ResourceItem {
    fn from_save(r: ResourceSave<Vec<InventoryItem>>, dirty: &Rc<Cell<bool>>) -> Result<Res, Fail> {
        let items: Result<Vec<Value>, Fail> = r.items.into_iter().map(loose_item).collect();
        let list = ArrayListObject::default();
        *list.0.borrow_mut() = objects(&items?);
        Ok(Rc::new(ResourceItem {
            id: r.id,
            io: r.io,
            locked: Cell::new(r.locked),
            progress: Cell::new(r.progress),
            capacity: r.capacity,
            stack_any: r.stack_any,
            items: Rc::new(list),
            dirty: Cell::new(true),
            group_dirty: dirty.clone(),
            temporary: false,
        }))
    }

    /// `ResourceFactory.createResource` of the blueprint CraftLogic.canStartWithInventoryItems makes, with its items
    pub fn temporary(items: &[Value]) -> Res {
        let list = ArrayListObject::default();
        *list.0.borrow_mut() = objects(items);
        Rc::new(ResourceItem {
            id: "temp".into(),
            io: ResourceIo::Input,
            locked: Cell::new(false),
            progress: Cell::new(0.0),
            capacity: items.len() as f32,
            stack_any: false,
            items: Rc::new(list),
            dirty: Cell::new(true),
            group_dirty: Rc::default(),
            temporary: true,
        })
    }

    pub fn stored(&self) -> Vec<Value> {
        values(&self.items)
    }
    pub fn len(&self) -> usize {
        self.items.0.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn is_full(&self) -> bool {
        self.len() as f32 >= self.capacity
    }
    pub fn free_item_capacity(&self) -> i32 {
        self.capacity as i32 - self.len() as i32
    }
    fn set_dirty(&self) {
        self.dirty.set(true);
        self.group_dirty.set(true);
    }

    /// ResourceItem.peekItem(int): counted from the last one
    pub fn peek(&self, offset: i32) -> Option<Value> {
        let items = self.stored();
        let index = items.len().checked_sub(1)?;
        items
            .get(index.checked_sub(offset.max(0) as usize)?)
            .cloned()
    }

    fn contains(&self, item: &Value) -> bool {
        position(&self.stored(), item).is_some()
    }

    /// CraftUtil.canItemsStack(this.peekItem().getScriptItem(), item, true) || this.stackAnyItem
    fn can_stack_script(&self, s: &Js, item: usize) -> Result<bool, Fail> {
        Ok(match self.peek(0) {
            Some(i) => self.stack_any || script_index(s, &i)? == item,
            None => true,
        })
    }

    /// ResourceItem.canStackItem(Item)
    pub fn can_stack_item(&self, s: &Js, item: usize) -> Result<bool, Fail> {
        Ok(self.is_empty() || !self.is_full() && self.can_stack_script(s, item)?)
    }

    /// CraftUtil.canResourceFitItem. A made item is never the one already on top.
    pub fn can_fit(&self, s: &Js, item: usize) -> Result<bool, Fail> {
        Ok(!self.is_full() && self.free_item_capacity() >= 1 && self.can_stack_item(s, item)?)
    }

    /// ResourceItem.acceptsItem
    fn accepts(&self, s: &Js, item: &Value) -> Result<bool, Fail> {
        Ok(!self.locked.get()
            && !self.is_full()
            && !self.contains(item)
            && self.can_stack_script(s, script_index(s, item)?)?)
    }

    /// ResourceItem.offerItem(item, ignoreFilters, force, syncEntity): whether it was taken (the original gives null
    /// then, else the item)
    pub fn offer(
        &self,
        s: &Js,
        t: &mut KahluaThread,
        item: &Value,
        force: bool,
    ) -> Result<bool, Fail> {
        if force && (self.contains(item) || self.is_full()) {
            return Ok(false);
        }
        if !force && !self.accepts(s, item)? {
            return Ok(false);
        }
        if !self.temporary {
            // InventoryItem.RemoveFromContainer
            let container = container_of(item_of(item)?)?;
            if let Some(w) = item_ops::lies_on(item)? {
                transmit_remove(s, t, &w)?;
            }
            if let Some(c) = container {
                do_remove_item(&c, item)?;
            }
        }
        self.items
            .0
            .borrow_mut()
            .push(Object::Userdata(item.clone()));
        self.set_dirty();
        Ok(true)
    }

    /// ResourceItem.removeItem
    pub fn remove(&self, item: &Value) -> bool {
        let Some(at) = position(&self.stored(), item) else {
            return false;
        };
        self.items.0.borrow_mut().remove(at);
        self.set_dirty();
        true
    }

    /// ResourceItem.pollItem(false, true)
    fn poll(&self) -> Object {
        if self.locked.get() {
            return Object::Nil;
        }
        let last = self.items.0.borrow_mut().pop();
        if last.is_some() {
            self.set_dirty();
        }
        last.unwrap_or(Object::Nil)
    }

    /// ResourceItem.removeAllItems
    fn remove_all(&self, s: &Js, list: &ArrayListObject, of: Option<usize>) -> Result<(), Fail> {
        if !self.locked.get() {
            match of {
                Some(of) => {
                    for i in self.stored().iter().rev() {
                        if script_index(s, i)? == of {
                            list.0.borrow_mut().push(Object::Userdata(i.clone()));
                            let at = position(&self.stored(), i).ok_or_else(npe)?;
                            self.items.0.borrow_mut().remove(at);
                        }
                    }
                }
                None => {
                    let all = std::mem::take(&mut *self.items.0.borrow_mut());
                    list.0.borrow_mut().extend(all);
                }
            }
        }
        if !list.0.borrow().is_empty() {
            self.set_dirty();
        }
        Ok(())
    }

    /// Resource.DoTooltip(ObjectTooltip, Layout), then ResourceItem's
    fn tooltip_rows(&self, s: &Js, layout: &LayoutObject) -> Result<(), Fail> {
        let label = |key: &str| Ok::<_, Fail>(format!("{}:", entity_text(s, key)?));
        if self.locked.get() {
            let row = layout.add_item();
            row.set_label(label("EC_Locked")?, [0.9, 0.3, 0.3, 1.0]);
        }
        if self.progress.get() > 0.0 {
            let row = layout.add_item();
            row.set_label(label("EC_Progress")?, [1.0, 1.0, 0.8, 1.0]);
            row.set_progress(self.progress.get() as f32, [0.0, 1.0, 0.0, 1.0]);
        }
        let row = layout.add_item();
        row.set_label(label("EC_Stored")?, [1.0, 1.0, 0.8, 1.0]);
        row.set_value(format!("{}/{}", self.len(), self.capacity as i32), [1.0; 4]);
        Ok(())
    }

    /// ResourceItem.DoTooltip(ObjectTooltip)
    fn do_tooltip(&self, s: &Js, t: &mut KahluaThread, ui: &Value) -> Result<(), Fail> {
        let ui = tooltip(s, ui)?;
        let layout = ui.begin_layout();
        layout.set_min_widths(80, 0);
        self.tooltip_rows(s, &layout)?;
        let mut y = layout.render(ui.pad_left(), ui.pad_top(), &ui)?;
        let layout = ui.begin_layout();
        layout.set_min_widths(80, 0);
        let mut offset_y = 0;
        let mut rendered = Vec::new();
        let mut tooltip_y = y;
        for i in 0..self.len() as i32 {
            let Some(item) = self.peek(i) else { continue };
            let script = script_index(s, &item)?;
            if rendered.contains(&script) {
                continue;
            }
            offset_y = crate::zombie::lua::item_tooltip::do_tooltip_in(
                s, t, &item, &ui, &layout, tooltip_y,
            )?;
            tooltip_y += ui.line_spacing();
            rendered.push(script);
        }
        y = layout.render(ui.pad_left(), y.max(offset_y), &ui)? + ui.pad_bottom();
        ui.set_height(f64::from(y));
        if ui.width() < 150.0 {
            ui.set_width(150.0);
        }
        Ok(())
    }
}

/// Translator.getEntityText
pub(super) fn entity_text(s: &Js, key: &str) -> Result<String, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let v = client.translator.borrow().get_entity_text(key);
    Ok(v)
}

/// Resources.load. `addResourceInternal`: a second resource with the same id is left out.
pub(super) fn load_groups(s: &Js, bytes: &[u8]) -> Result<Vec<Rc<ResourceGroup>>, Fail> {
    let groups: Groups<Vec<InventoryItem>> = with_factory(s, |f| {
        let mut b = ByteBuffer::wrap(bytes);
        crate::zombie::entity::components::component_save::load_resources(&mut b, &mut |b| {
            read_items(b, f)
        })
    })?;
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Rc<ResourceGroup>> = Vec::new();
    for (name, all) in groups {
        let dirty = Rc::new(Cell::new(true));
        let mut resources = Vec::new();
        for r in all {
            if !seen.contains(&r.id) {
                seen.push(r.id.clone());
                resources.push(ResourceItem::from_save(r, &dirty)?);
            }
        }
        if !resources.is_empty() {
            out.push(Rc::new(ResourceGroup {
                name,
                resources,
                dirty,
            }));
        }
    }
    Ok(out)
}

/// Resources.save
pub(super) fn save_groups(s: &Js, groups: &[Rc<ResourceGroup>]) -> Result<Vec<u8>, Fail> {
    let mut all: Groups<Vec<u8>> = Vec::new();
    for g in groups {
        let mut resources = Vec::new();
        for r in &g.resources {
            resources.push(ResourceSave {
                id: r.id.clone(),
                io: r.io,
                locked: r.locked.get(),
                progress: r.progress.get(),
                capacity: r.capacity,
                stack_any: r.stack_any,
                items: items_bytes(s, &r.stored())?,
            });
        }
        all.push((g.name.clone(), resources));
    }
    let mut items = |v: &Vec<u8>, w: &mut ByteBufferWriter| {
        w.put_bytes(v);
        Ok(())
    };
    crate::zombie::entity::components::component_save::save_resources(&all, &mut items)
        .map_err(|e| not_ported(&e))
}

/// The ResourceIO of an argument; None for null
pub(super) fn io_arg(o: &Object) -> Result<Option<ResourceIo>, Fail> {
    Ok(enum_name(o, IO)?.and_then(ResourceIo::from_name))
}

/// The Item argument, as the script's index; None for null
fn script_arg(cf: &FrameRef, i: i32) -> Result<Option<usize>, Fail> {
    use crate::zombie::lua::exposed_game::ItemObject;
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => {
            let o = u.as_any().downcast_ref::<ItemObject>().ok_or_else(npe)?;
            Ok(Some(o.0))
        }
        _ => Err(npe()),
    }
}

fn is_script(o: &Object) -> bool {
    use crate::zombie::lua::exposed_game::ItemObject;
    matches!(o, Object::Userdata(u) if u.as_any().is::<ItemObject>())
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        RESOURCE | RESOURCE_ITEM => resource_method(name),
        GROUP => group_method(name),
        _ => None,
    }
}

fn resource_method(name: &str) -> Option<Imp> {
    fn me(cf: &FrameRef) -> Result<Res, Fail> {
        own::<ResourceItem>(&cf.get(0))
    }
    macro_rules! get {
        ($ret:ident, |$r:ident| $body:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                let $r = me(cf)?;
                $ret(cf, $body)
            }
        };
    }
    fn first(v: Option<Value>) -> Object {
        v.map_or(Object::Nil, Object::Userdata)
    }
    fn by_id(r: &ResourceItem, cf: &FrameRef) -> Result<Option<Value>, Fail> {
        let id = int_arg(cf, 1)?;
        for i in r.stored() {
            if read_item(&i, |i| Ok(i.id))? == id {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
    Some(match name {
        "getId" => get!(ret_str, |r| Some(&r.id)),
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            ret(cf, enum_field(s, TYPE, "Item"))
        },
        "getIO" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, enum_field(s, IO, me(cf)?.io.name()))
        },
        "getChannel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            ret(cf, enum_field(s, CHANNEL, "NO_CHANNEL"))
        },
        "getFilterName" => get!(ret, |_r| Object::Nil),
        "isLocked" => get!(ret_bool, |r| r.locked.get()),
        "setLocked" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (r, v) = (me(cf)?, bool_arg(cf, 1)?);
            if r.locked.replace(v) != v {
                r.set_dirty();
            }
            Ok(0)
        },
        "getProgress" => get!(ret, |r| Object::Number(r.progress.get())),
        "setProgress" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let r = me(cf)?;
            let v = f64::from(crate::zombie::lua::exposed_methods::float_arg(cf, 1)?);
            if r.progress.replace(v) != v {
                r.set_dirty();
            }
            Ok(0)
        },
        "isDirty" => get!(ret_bool, |r| r.dirty.get()),
        "setDirty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?.set_dirty();
            Ok(0)
        },
        "isTemporary" => get!(ret_bool, |r| r.temporary),
        "isAutoDecay" => get!(ret_bool, |_r| false),
        "canMoveItemsToOutput" => get!(ret_bool, |_r| true),
        "isStackAnyItem" => get!(ret_bool, |r| r.stack_any),
        "isEmpty" => get!(ret_bool, |r| r.is_empty()),
        "isFull" => get!(ret_bool, |r| r.is_full()),
        "storedSize" => get!(ret_int, |r| r.len() as i32),
        "getItemCapacity" => get!(ret_int, |r| r.capacity as i32),
        "getFreeItemCapacity" => get!(ret_int, |r| r.free_item_capacity()),
        // getItemAmount(), getItemAmount(Item)
        "getItemAmount" => |s, _, cf, n| {
            let r = me(cf)?;
            if want_one_of(n, &[0, 1])? == 0 {
                return ret_int(cf, r.len() as i32);
            }
            let of = script_arg(cf, 1)?;
            let mut count = 0;
            for i in r.stored() {
                count += i32::from(Some(script_index(s, &i)?) == of);
            }
            ret_int(cf, count)
        },
        "getItemUses" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let input = match input_arg(cf, 1)? {
                Some(io) => Some(input_info(s, io)?),
                None => None,
            };
            use crate::zombie::entity::components::resources::resource_type::ResourceType as T;
            let of = input.as_ref().map_or(T::Item, |i| i.r#type());
            let count = input.is_some_and(|i| i.is_item_count());
            let mut uses = 0.0f32;
            for i in me(cf)?.stored() {
                uses += match of {
                    T::Item if count => 1.0,
                    T::Item => read_item(&i, |i| Ok(current_uses(i)))? as f32,
                    T::Fluid => read_item(&i, |i| Ok(container_amount(i)))?.unwrap_or(0.0),
                    _ => 0.0,
                };
            }
            ret_float(cf, uses)
        },
        "getStoredItems" => get!(ret, |r| ud(r.items.clone())),
        "getStoredItemsOfType" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let of = script_arg(cf, 1)?;
            let mut out = Vec::new();
            for i in me(cf)?.stored() {
                if Some(script_index(s, &i)?) == of {
                    out.push(Object::Userdata(i));
                }
            }
            ret(cf, as_list(out))
        },
        "getUniqueItems" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let mut out = Vec::new();
            for i in me(cf)?.stored() {
                let script = script_index(s, &i)?;
                if !out.contains(&script) {
                    out.push(script);
                }
            }
            let out = out.into_iter().map(|i| item_object(s, i)).collect();
            ret(cf, as_list(out))
        },
        "peekItem" => |_, _, cf, n| {
            let offset = match want_one_of(n, &[0, 1])? {
                0 => 0,
                _ => int_arg(cf, 1)?,
            };
            let v = me(cf)?.peek(offset);
            ret(cf, first(v))
        },
        "containsItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = item_arg(cf, 1)?;
            ret_bool(cf, me(cf)?.contains(&i))
        },
        // acceptsItem(InventoryItem[, boolean ignoreFilters])
        "acceptsItem" => |s, _, cf, n| {
            want_one_of(n, &[1, 2])?;
            if matches!(cf.get(1), Object::Nil) {
                return ret_bool(cf, false);
            }
            let i = item_arg(cf, 1)?;
            let v = me(cf)?.accepts(s, &i)?;
            ret_bool(cf, v)
        },
        // canStackItem(InventoryItem), canStackItem(Item)
        "canStackItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = cf.get(1);
            if matches!(o, Object::Nil) {
                return ret_bool(cf, false);
            }
            let script = if is_script(&o) {
                script_arg(cf, 1)?.ok_or_else(npe)?
            } else {
                script_index(s, &item_arg(cf, 1)?)?
            };
            let v = me(cf)?.can_stack_item(s, script)?;
            ret_bool(cf, v)
        },
        // offerItem(item[, ignoreFilters[, force, syncEntity]]): null once taken
        "offerItem" => |s, t, cf, n| {
            let given = want_one_of(n, &[1, 2, 4])?;
            let o = cf.get(1);
            if matches!(o, Object::Nil) {
                return ret(cf, Object::Nil);
            }
            let i = item_arg(cf, 1)?;
            let force = given == 4 && bool_arg(cf, 3)?;
            let taken = me(cf)?.offer(s, t, &i, force)?;
            ret(cf, if taken { Object::Nil } else { o })
        },
        // offerItems(List[, ignoreFilters])
        "offerItems" => |s, t, cf, n| {
            want_one_of(n, &[1, 2])?;
            let r = me(cf)?;
            let mut added = Vec::new();
            for i in values(&*list_arg(&cf.get(1))?) {
                if r.is_full() {
                    break;
                }
                if r.offer(s, t, &i, false)? {
                    added.push(Object::Userdata(i));
                }
            }
            ret(cf, as_list(added))
        },
        // removeAllItems(ArrayList[, Item])
        "removeAllItems" => |s, _, cf, n| {
            let of = match want_one_of(n, &[1, 2])? {
                2 => script_arg(cf, 2)?,
                _ => None,
            };
            let list = match cf.get(1) {
                Object::Nil => as_list(Vec::new()),
                o => o,
            };
            me(cf)?.remove_all(s, &*list_arg(&list)?, of)?;
            ret(cf, list)
        },
        // pollItem(), pollItem(boolean force, boolean syncEntity)
        "pollItem" => |_, _, cf, n| {
            let given = want_one_of(n, &[0, 2])?;
            let r = me(cf)?;
            let locked = r.locked.get();
            if given == 2 && bool_arg(cf, 1)? {
                r.locked.set(false);
            }
            let v = r.poll();
            r.locked.set(locked);
            ret(cf, v)
        },
        "getItemById" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = by_id(&*me(cf)?, cf)?;
            ret(cf, first(v))
        },
        "removeItemById" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let r = me(cf)?;
            let v = by_id(&r, cf)?;
            if let Some(i) = &v {
                r.remove(i);
            }
            ret(cf, first(v))
        },
        "removeItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = item_arg(cf, 1)?;
            let there = me(cf)?.remove(&i);
            ret(cf, first(there.then_some(i)))
        },
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let r = me(cf)?;
            r.items.0.borrow_mut().clear();
            r.set_dirty();
            Ok(0)
        },
        // only a server sends it
        "sync" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            Ok(0)
        },
        // DoTooltip(ObjectTooltip), DoTooltip(ObjectTooltip, Layout)
        "DoTooltip" => |s, t, cf, n| {
            let given = want_one_of(n, &[1, 2])?;
            let r = me(cf)?;
            if given == 2 {
                if !matches!(cf.get(2), Object::Nil) {
                    r.tooltip_rows(s, &*own::<LayoutObject>(&cf.get(2))?)?;
                }
                return Ok(0);
            }
            let Object::Userdata(ui) = cf.get(1) else {
                return Err(npe());
            };
            r.do_tooltip(s, t, &ui)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn group_method(name: &str) -> Option<Imp> {
    fn me(cf: &FrameRef) -> Result<Rc<ResourceGroup>, Fail> {
        own::<ResourceGroup>(&cf.get(0))
    }
    Some(match name {
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&me(cf)?.name))
        },
        "getResources" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, resource_list(&me(cf)?.resources))
        },
        "size" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, me(cf)?.resources.len() as i32)
        },
        "isDirty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, me(cf)?.dirty.get())
        },
        _ => return None,
    })
}

pub(super) fn resource_list(v: &[Res]) -> Object {
    as_list(v.iter().cloned().map(ud).collect())
}

/// ResourceUpdateSystem: the group's marks are taken off. Whether any was set
pub(super) fn reset_dirty(groups: &[Rc<ResourceGroup>]) -> bool {
    let mut any = false;
    for g in groups {
        any |= g.dirty.replace(false);
        g.resources.iter().for_each(|r| r.dirty.set(false));
    }
    any
}
