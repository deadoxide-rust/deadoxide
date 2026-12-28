//! zombie.vehicles.VehiclePart, VehicleDoor, VehicleWindow and VehicleLight as the live objects Lua holds.
//! Ownership restructured: the vehicle is a weak link, the script part an index into the vehicle's script, the
//! installed item a Lua item value that holds itself. Every field is its own cell: the Lua functions of the parts
//! (`Vehicles.Create.*`, `Vehicles.Update.*`) call back into the part and its vehicle.
//! NOT PORTED: the part's own entity components (kept raw) and network updates.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::vehicle::VehicleObject;
use super::Cx;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemType};
use crate::zombie::inventory::item_picker_roll::{script_float, script_int};
use crate::zombie::lua::exposed_global_objects::saved_table;
use crate::zombie::lua::exposed_inventory_item::write_item;
use crate::zombie::lua::exposed_item_container::MapContainerObject;
use crate::zombie::lua::exposed_methods::{copy_table, npe, ud};
use crate::zombie::lua::exposer::{class_named, Fail};
use crate::zombie::lua::item_place::{item_of, read_item};
use crate::zombie::scripting::objects::vehicle_script::{
    Anim, Container, Model, Part, VehicleScript,
};
use crate::zombie::vehicles::vehicle_part as saved;

/// zombie.vehicles.VehicleDoor
#[derive(Default)]
pub struct VehicleDoor {
    pub open: Cell<bool>,
    pub locked: Cell<bool>,
    pub lock_broken: Cell<bool>,
}

/// zombie.vehicles.VehicleWindow
pub struct VehicleWindow {
    pub openable: Cell<bool>,
    pub open: Cell<bool>,
    pub open_delta: Cell<f32>,
}

/// zombie.vehicles.VehicleLight
#[derive(Clone, Copy)]
pub struct VehicleLight {
    pub active: bool,
    pub offset: [f32; 3],
    pub dist: f32,
    pub intensity: f32,
    pub dot: f32,
    pub focusing: i32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Default for VehicleLight {
    fn default() -> Self {
        VehicleLight {
            active: false,
            offset: [0.0; 3],
            dist: 16.0,
            intensity: 1.0,
            dot: 0.96,
            focusing: 0,
            r: 1.0,
            g: 0.8235294,
            b: 0.7058824,
        }
    }
}

/// Which object of a part a Lua value is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PartPiece {
    Door,
    Window,
    Light,
}

/// The VehicleDoor, VehicleWindow or VehicleLight of a part as a Lua value (one object per part).
pub struct PieceObject {
    pub part: Weak<VehiclePartObject>,
    pub piece: PartPiece,
}

impl Userdata for PieceObject {
    fn class(&self) -> &'static JavaClass {
        class_named(match self.piece {
            PartPiece::Door => "zombie.vehicles.VehicleDoor",
            PartPiece::Window => "zombie.vehicles.VehicleWindow",
            PartPiece::Light => "zombie.vehicles.VehicleLight",
        })
    }
    fn java_to_string(&self) -> String {
        format!(
            "{}@{:x}",
            self.class().name,
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub type Item = Rc<dyn Userdata>;

/// zombie.vehicles.VehiclePart
pub struct VehiclePartObject {
    /// `vehicle`
    pub vehicle: Weak<VehicleObject>,
    pub part_id: RefCell<Option<String>>,
    /// `scriptPart`: the vehicle's script and the index of the part in it
    pub script_part: RefCell<Option<(Rc<VehicleScript>, usize)>>,
    pub container: RefCell<Option<Rc<MapContainerObject>>>,
    pub item: RefCell<Option<Item>>,
    pub mod_data: RefCell<Option<TableRef>>,
    pub last_updated: Cell<f32>,
    pub created: Cell<bool>,
    pub parent: RefCell<Weak<VehiclePartObject>>,
    pub children: RefCell<Vec<Weak<VehiclePartObject>>>,
    pub category: RefCell<Option<String>>,
    pub condition: Cell<i32>,
    pub specific_item: Cell<bool>,
    pub wheel_friction: Cell<f32>,
    pub mechanic_skill_installer: Cell<i32>,
    pub suspension_damping: Cell<f32>,
    pub suspension_compression: Cell<f32>,
    pub engine_loudness: Cell<f32>,
    pub durability: Cell<f32>,
    pub door: RefCell<Option<Rc<VehicleDoor>>>,
    pub window: RefCell<Option<Rc<VehicleWindow>>>,
    pub light: Cell<Option<VehicleLight>>,
    /// the Lua values of `door`, `window` and `light`
    pieces: RefCell<[Option<Rc<PieceObject>>; 3]>,
    /// `deviceData`
    pub device: RefCell<Option<Rc<super::device::DeviceObject>>>,
    /// The saved DeviceData until `device` is made from it
    pub saved_device: RefCell<Option<crate::zombie::radio::devices::device_data::DeviceData>>,
    /// `loadEntity`: kept as it was read
    #[allow(clippy::type_complexity)]
    pub components: RefCell<Option<Vec<(i16, Vec<u8>)>>>,
    pub me: Weak<VehiclePartObject>,
}

impl Userdata for VehiclePartObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.vehicles.VehiclePart")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.vehicles.VehiclePart@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.vehicles.VehiclePart.getNumberByCondition
pub fn get_number_by_condition(number: f32, mut cond: f32, min: f32) -> f32 {
    cond += 20.0 * (100.0 - cond) / 100.0;
    let cond_delta = cond / 100.0;
    crate::java::math_round_f32(min.max(number * cond_delta) * 100.0) as f32 / 100.0
}

/// What the parts read of an item and its script.
pub struct ItemStats {
    pub condition: i32,
    pub condition_max: i32,
    pub max_capacity: i32,
    pub item_capacity: f32,
    pub item_type: ItemType,
    pub suspension_compression: f32,
    pub suspension_damping: f32,
    pub engine_loudness: f32,
    pub durability: f32,
    pub brake_force: f32,
    pub wheel_friction: f32,
    pub chance_to_spawn_damaged: i32,
}

/// The InventoryItem getters above (their fields come from the item's script, Item.InstanceItem).
pub fn item_stats(cx: &mut Cx, item: &Item) -> Result<ItemStats, Fail> {
    crate::zombie::lua::container_items::with_script_and_all(cx.s, item, |i, script, _| ItemStats {
        condition: i.condition,
        condition_max: i.condition_max,
        max_capacity: i.max_capacity,
        item_capacity: i.item_capacity,
        item_type: i.item_type,
        suspension_compression: script_float(script, "suspensionCompression"),
        suspension_damping: script_float(script, "suspensionDamping"),
        engine_loudness: script_float(script, "engineLoudness"),
        durability: script_float(script, "durability"),
        brake_force: script_float(script, "brakeForce"),
        wheel_friction: script_float(script, "wheelFriction"),
        chance_to_spawn_damaged: script_int(script, "chanceToSpawnDamaged"),
    })
}

fn on_item(item: &Item, f: impl FnOnce(&mut InventoryItem)) -> Result<(), Fail> {
    write_item(&item_of(item)?.place(), f)
}

impl VehiclePartObject {
    /// zombie.vehicles.VehiclePart(VehiclePartOwner)
    pub fn new(vehicle: Weak<VehicleObject>) -> Rc<Self> {
        Rc::new_cyclic(|me| VehiclePartObject {
            vehicle,
            part_id: RefCell::new(None),
            script_part: RefCell::new(None),
            container: RefCell::new(None),
            item: RefCell::new(None),
            mod_data: RefCell::new(None),
            last_updated: Cell::new(-1.0),
            created: Cell::new(false),
            parent: RefCell::new(Weak::new()),
            children: RefCell::new(Vec::new()),
            category: RefCell::new(None),
            condition: Cell::new(-1),
            specific_item: Cell::new(true),
            wheel_friction: Cell::new(0.0),
            mechanic_skill_installer: Cell::new(0),
            suspension_damping: Cell::new(0.0),
            suspension_compression: Cell::new(0.0),
            engine_loudness: Cell::new(0.0),
            durability: Cell::new(0.0),
            door: RefCell::new(None),
            window: RefCell::new(None),
            light: Cell::new(None),
            pieces: RefCell::new([None, None, None]),
            device: RefCell::new(None),
            saved_device: RefCell::new(None),
            components: RefCell::new(None),
            me: me.clone(),
        })
    }

    pub fn owner(&self) -> Result<Rc<VehicleObject>, Fail> {
        self.vehicle.upgrade().ok_or_else(npe)
    }

    /// `scriptPart`, read by `f`.
    pub fn script<R>(&self, f: impl FnOnce(&Part) -> R) -> Option<R> {
        let at = self.script_part.borrow().clone();
        at.and_then(|(script, i)| script.parts.get(i).map(f))
    }

    fn script_container<R>(&self, f: impl FnOnce(&Container) -> R) -> Option<R> {
        self.script(|p| p.container.as_ref().map(f)).flatten()
    }

    /// The Lua value of the door, window or light (None: the part has none).
    pub fn piece(&self, piece: PartPiece) -> Object {
        let has = match piece {
            PartPiece::Door => self.door.borrow().is_some(),
            PartPiece::Window => self.window.borrow().is_some(),
            PartPiece::Light => self.light.get().is_some(),
        };
        if !has {
            return Object::Nil;
        }
        let mut pieces = self.pieces.borrow_mut();
        let o = pieces[piece as usize].get_or_insert_with(|| {
            Rc::new(PieceObject {
                part: self.me.clone(),
                piece,
            })
        });
        ud(o.clone())
    }

    /// zombie.vehicles.VehiclePart.setItemContainer
    pub fn set_item_container(&self, container: Option<Rc<MapContainerObject>>) {
        if let Some(c) = &container {
            *c.vehicle_part.borrow_mut() = self.me.clone();
        }
        *self.container.borrow_mut() = container;
    }
    pub fn get_item_container(&self) -> Option<Rc<MapContainerObject>> {
        self.container.borrow().clone()
    }

    pub fn has_mod_data(&self) -> bool {
        let t = self.mod_data.borrow();
        t.as_ref().is_some_and(|t| !t.borrow().is_empty())
    }
    pub fn get_mod_data(&self) -> TableRef {
        let mut t = self.mod_data.borrow_mut();
        t.get_or_insert_with(KahluaTableImpl::new_ref).clone()
    }

    /// zombie.vehicles.VehiclePart.getId
    pub fn get_id(&self) -> Option<String> {
        match self.script(|p| p.id.clone()) {
            Some(id) => id,
            None => self.part_id.borrow().clone(),
        }
    }
    pub fn is_id(&self, id: &str) -> bool {
        self.get_id().as_deref() == Some(id)
    }

    /// zombie.vehicles.VehiclePart.getIndex
    pub fn get_index(&self) -> Result<i32, Fail> {
        let v = self.owner()?;
        let parts = v.parts.borrow();
        let i = parts.parts.iter().position(|p| std::ptr::eq(&**p, self));
        Ok(i.map_or(-1, |i| i as i32))
    }
    pub fn get_area(&self) -> Option<String> {
        self.script(|p| p.area.clone()).flatten()
    }
    pub fn get_item_type(&self) -> Option<Vec<String>> {
        self.script(|p| p.item_type.clone()).flatten()
    }
    /// zombie.vehicles.VehiclePart.getTable: a copy of the script's table
    pub fn get_table(&self, id: Option<&str>) -> Result<Option<TableRef>, Fail> {
        let t = self.script(|p| {
            let tables = p.tables.as_ref()?;
            let t = tables.iter().find(|(k, _)| k.as_deref() == id)?;
            Some(t.1.to_live())
        });
        match t.flatten() {
            Some(t) => Ok(Some(copy_table(None, Some(&t)).map_err(Fail::Lua)?)),
            None => Ok(None),
        }
    }

    pub fn get_inventory_item(&self) -> Option<Item> {
        self.item.borrow().clone()
    }

    /// zombie.vehicles.VehiclePart.setInventoryItem(InventoryItem, int)
    pub fn set_inventory_item(
        &self,
        cx: &mut Cx,
        item: Option<Item>,
        mechanic_skill: i32,
    ) -> Result<(), Fail> {
        *self.item.borrow_mut() = item.clone();
        self.do_inventory_item_stats(cx, item.as_ref(), mechanic_skill)?;
        let owner = self.owner()?;
        owner.update_total_mass(cx)?;
        owner.do_damage_overlay.set(true);
        if self.is_set_all_models_visible() {
            self.set_all_models_visible(cx, item.is_some())?;
        }
        owner.update_part_stats(cx)?;
        owner.update_bullet_stats(cx)
    }
    /// zombie.vehicles.VehiclePart.isInventoryItemUninstalled
    pub fn is_inventory_item_uninstalled(&self) -> bool {
        self.get_item_type().is_some_and(|t| !t.is_empty()) && self.item.borrow().is_none()
    }
    pub fn is_set_all_models_visible(&self) -> bool {
        self.script(|p| p.set_all_models_visible).unwrap_or(false)
    }
    /// zombie.vehicles.VehiclePart.setAllModelsVisible
    pub fn set_all_models_visible(&self, cx: &mut Cx, visible: bool) -> Result<(), Fail> {
        let count = self.script(|p| p.models.as_ref().map_or(0, Vec::len));
        for i in 0..count.unwrap_or(0) {
            let me = self.me.upgrade().ok_or_else(npe)?;
            self.owner()?.set_model_visible(cx, &me, i, visible)?;
        }
        Ok(())
    }
    /// zombie.vehicles.VehiclePart.doInventoryItemStats
    pub fn do_inventory_item_stats(
        &self,
        cx: &mut Cx,
        new_item: Option<&Item>,
        mechanic_skill: i32,
    ) -> Result<(), Fail> {
        if let Some(item) = new_item {
            if self.is_container() {
                let i = item_stats(cx, item)?;
                let affects = self.script_container(|c| c.condition_affects_capacity);
                if i.max_capacity > 0 && affects == Some(true) {
                    let cap =
                        get_number_by_condition(i.max_capacity as f32, i.condition as f32, 5.0);
                    self.set_container_capacity(cap as i32);
                } else if i.max_capacity > 0 {
                    self.set_container_capacity(i.max_capacity);
                }
                self.set_container_content_amount(cx, i.item_capacity, false, false)?;
            }
            let i = item_stats(cx, item)?;
            let by = |v: f32, min| get_number_by_condition(v, i.condition as f32, min);
            self.suspension_compression
                .set(by(i.suspension_compression, 0.6));
            self.suspension_damping.set(by(i.suspension_damping, 0.6));
            if i.engine_loudness > 0.0 {
                self.engine_loudness.set(by(i.engine_loudness, 10.0));
            }
            self.set_condition(cx, i.condition)?;
            self.mechanic_skill_installer.set(mechanic_skill);
            self.set_durability(i.durability);
        } else {
            if let Some(capacity) = self.script_container(|c| c.capacity) {
                self.set_container_capacity(if capacity > 0 { capacity } else { 0 });
            }
            self.mechanic_skill_installer.set(0);
            self.set_container_content_amount(cx, 0.0, false, false)?;
            self.suspension_compression.set(0.0);
            self.suspension_damping.set(0.0);
            self.wheel_friction.set(0.0);
            self.engine_loudness.set(0.0);
        }
        Ok(())
    }

    /// The end of setRandomCondition and setGeneralCondition: the sandbox's car condition, the clamp and the item.
    fn finish_condition(
        &self,
        cx: &mut Cx,
        item: Option<&Item>,
        mut cond: f32,
    ) -> Result<(), Fail> {
        match cx.sandbox_int("CarGeneralCondition")? {
            1 => {
                let max = cx.rand(|r| r.next_float(cond * 0.3, cond * 0.9))?;
                cond -= cx.rand(|r| r.next_float(cond * 0.3, max))?;
            }
            2 => cond -= cx.rand(|r| r.next_float(cond * 0.1, cond * 0.3))?,
            4 => cond += cx.rand(|r| r.next_float(cond * 0.2, cond * 0.4))?,
            5 => cond += cx.rand(|r| r.next_float(cond * 0.5, cond * 0.9))?,
            _ => {}
        }
        cond = 0.0f32.max(cond);
        cond = 100.0f32.min(cond);
        self.set_condition(cx, cond as i32)?;
        if let Some(item) = item {
            on_item(item, |i| i.set_condition(self.condition.get()))?;
        }
        Ok(())
    }

    /// zombie.vehicles.VehiclePart.setRandomCondition
    pub fn set_random_condition(&self, cx: &mut Cx, item: Option<&Item>) -> Result<(), Fail> {
        let v = self.owner()?;
        let vehicle_type = v.vehicle_type(cx);
        let stats = item.map(|i| item_stats(cx, i)).transpose()?;
        let mut max = stats.as_ref().map_or(100, |i| i.condition_max);
        if v.is_good_car.get() {
            let c = cx.rand(|r| r.next_range(max - max / 3, max))?;
            self.set_condition(cx, c)?;
            if let Some(item) = item {
                on_item(item, |i| i.set_condition(self.condition.get()))?;
            }
            return Ok(());
        }
        if let Some(t) = &vehicle_type {
            let quality = cx.rand(|r| t.get_random_base_vehicle_quality(r))?;
            max = pz_math::fastfloor(max as f32 * quality);
        }
        let to_damage = vehicle_type.as_ref().map_or(0, |t| t.chance_to_part_damage);
        let mut cond = 100.0f32;
        if let Some(i) = &stats {
            let chance = i.chance_to_spawn_damaged + to_damage;
            if chance > 0 && cx.rand(|r| r.next(100))? < chance {
                cond = cx.rand(|r| r.next_range(max - max / 2, max))? as f32;
            }
        } else if cx.rand(|r| r.next(100))? < 30 + to_damage {
            cond = cx.rand(|r| r.next_float(max as f32 * 0.5, max as f32))?;
        }
        self.finish_condition(cx, item, cond)
    }

    /// zombie.vehicles.VehiclePart.setGeneralCondition
    pub fn set_general_condition(
        &self,
        cx: &mut Cx,
        item: Option<&Item>,
        base_quality: f32,
        chance_to_spawn_damaged: f32,
    ) -> Result<(), Fail> {
        let max = (100.0 * base_quality) as i32;
        let mut cond = 100.0f32;
        if let Some(i) = item.map(|i| item_stats(cx, i)).transpose()? {
            let chance = i.chance_to_spawn_damaged + chance_to_spawn_damaged as i32;
            if chance > 0 && cx.rand(|r| r.next(100))? < chance {
                cond = cx.rand(|r| r.next_range(max - max / 2, max))? as f32;
            }
        } else {
            let chance = 30 + chance_to_spawn_damaged as i32;
            if cx.rand(|r| r.next(100))? < chance {
                cond = cx.rand(|r| r.next_float(max as f32 * 0.5, max as f32))?;
            }
        }
        self.finish_condition(cx, item, cond)
    }

    pub fn is_container(&self) -> bool {
        self.script(|p| p.container.is_some()).unwrap_or(false)
    }
    /// zombie.inventory.ItemContainer.getCapacity of this part's container: a quarter with someone on the seat
    pub fn item_container_capacity(&self) -> i32 {
        let shared = if self.is_occupied_seat() { 4 } else { 1 };
        self.get_item_container()
            .map_or(0, |c| (c.c.borrow().capacity / shared).min(1000))
    }
    /// zombie.vehicles.VehiclePart.getContainerCapacity (without a character: a character's traits change only the
    /// effective capacity of an item container, `effective_capacity`)
    pub fn get_container_capacity(&self) -> Result<i32, Fail> {
        let Some((affects, capacity)) =
            self.script_container(|c| (c.condition_affects_capacity, c.capacity))
        else {
            return Ok(0);
        };
        if self.get_item_container().is_some() {
            return Ok(self.item_container_capacity());
        }
        let Some(item) = self.get_inventory_item() else {
            return Ok(capacity);
        };
        let max = read_item(&item, |i| Ok(i.max_capacity))?;
        Ok(if affects {
            get_number_by_condition(max as f32, self.condition.get() as f32, 5.0) as i32
        } else {
            max
        })
    }
    pub fn set_container_capacity(&self, cap: i32) {
        if self.is_container() {
            if let Some(c) = self.get_item_container() {
                c.c.borrow_mut().capacity = cap;
            }
        }
    }
    pub fn get_container_content_type(&self) -> Option<String> {
        self.script_container(|c| c.content_type.clone()).flatten()
    }
    pub fn get_container_content_amount(&self) -> f32 {
        if !self.is_container() || !self.has_mod_data() {
            return 0.0;
        }
        let v = KahluaTableImpl::rawget(&self.get_mod_data(), &Object::str("contentAmount"));
        match v {
            Ok(Object::Number(d)) => d as f32,
            _ => 0.0,
        }
    }
    /// zombie.vehicles.VehiclePart.setContainerContentAmount(float, boolean, boolean)
    pub fn set_container_content_amount(
        &self,
        cx: &mut Cx,
        mut amount: f32,
        force: bool,
        no_update_mass: bool,
    ) -> Result<(), Fail> {
        let Some(mut cap) = self.script_container(|c| c.capacity) else {
            return Ok(());
        };
        let item = self.get_inventory_item();
        if let Some(item) = &item {
            cap = read_item(item, |i| Ok(i.max_capacity))?;
        }
        if !force {
            amount = amount.min(cap as f32);
        }
        amount = amount.max(0.0);
        let value = Object::Number(f64::from(amount));
        KahluaTableImpl::rawset(&self.get_mod_data(), Object::str("contentAmount"), value);
        if let Some(item) = &item {
            on_item(item, |i| i.item_capacity = amount)?;
        }
        if !no_update_mass {
            self.owner()?.update_total_mass(cx)?;
        }
        Ok(())
    }
    pub fn get_container_seat_number(&self) -> i32 {
        self.script_container(|c| c.seat).unwrap_or(-1)
    }
    /// zombie.vehicles.VehiclePart.getContainerCloseSound and its three siblings, by SoundMapKey
    pub fn get_container_sound(&self, id: &str) -> Option<String> {
        self.script_container(|c| {
            let s = c.sound_map.iter().find(|(k, _)| k == id);
            s.map(|(_, v)| v.clone())
        })
        .flatten()
    }
    /// zombie.vehicles.VehiclePart.isSeat
    pub fn is_seat(&self) -> bool {
        self.script_container(|c| c.seat_id.as_ref().is_some_and(|s| !s.is_empty()) && c.seat > -1)
            .unwrap_or(false)
    }
    /// The character of `getVehicle().getCharacter(getContainerSeatNumber())` of a seat's container
    pub fn is_occupied_seat(&self) -> bool {
        let v = self.vehicle.upgrade();
        self.is_seat()
            && v.is_some_and(|v| v.get_character(self.get_container_seat_number()).is_some())
    }
    /// zombie.vehicles.VehiclePart.isVehicleTrunk
    pub fn is_vehicle_trunk(&self) -> bool {
        self.get_id()
            .is_some_and(|id| id.to_lowercase().contains("truckbed"))
    }
    pub fn get_lua_function(&self, name: &str) -> Option<String> {
        self.script(|p| {
            let f = p.lua_functions.as_ref()?.iter().find(|(k, _)| k == name)?;
            Some(f.1.clone())
        })
        .flatten()
    }
    /// zombie.vehicles.VehiclePart.getScriptModelById, as its index
    pub fn get_script_model_by_id(&self, id: &str) -> Option<(usize, Model)> {
        self.script(|p| {
            let models = p.models.as_ref()?;
            let i = models.iter().position(|m| m.id.as_deref() == Some(id))?;
            Some((i, models[i].clone()))
        })
        .flatten()
    }
    /// zombie.vehicles.VehiclePart.setModelVisible
    pub fn set_model_visible(&self, cx: &mut Cx, id: &str, visible: bool) -> Result<(), Fail> {
        if let Some((i, _)) = self.get_script_model_by_id(id) {
            let me = self.me.upgrade().ok_or_else(npe)?;
            self.owner()?.set_model_visible(cx, &me, i, visible)?;
        }
        Ok(())
    }
    pub fn get_parent(&self) -> Option<Rc<VehiclePartObject>> {
        self.parent.borrow().upgrade()
    }
    pub fn get_child(&self, index: i32) -> Option<Rc<VehiclePartObject>> {
        let children = self.children.borrow();
        children.get(usize::try_from(index).ok()?)?.upgrade()
    }
    /// zombie.vehicles.VehiclePart.getEnclosingDoor, as the part that has it
    pub fn get_enclosing_door(&self) -> Option<Rc<VehiclePartObject>> {
        match (&*self.door.borrow(), self.get_parent()) {
            (None, Some(parent)) => parent.get_enclosing_door(),
            (Some(_), _) => self.me.upgrade(),
            _ => None,
        }
    }
    /// zombie.vehicles.VehiclePart.getChildWindow
    pub fn get_child_window(&self) -> Option<Rc<VehiclePartObject>> {
        let children = self.children.borrow();
        let mut children = children.iter().filter_map(Weak::upgrade);
        children.find(|c| c.window.borrow().is_some())
    }
    pub fn get_anim_by_id(&self, id: &str) -> Option<Anim> {
        self.script(|p| {
            let mut anims = p.anims.as_ref()?.iter();
            anims.find(|a| a.id.as_deref() == Some(id)).cloned()
        })
        .flatten()
    }

    /// zombie.vehicles.VehiclePart.getWheelIndex
    pub fn get_wheel_index(&self) -> i32 {
        let Some((script, i)) = self.script_part.borrow().clone() else {
            return -1;
        };
        let Some(wheel) = script.parts.get(i).and_then(|p| p.wheel.clone()) else {
            return -1;
        };
        let at = |w: &crate::zombie::scripting::objects::vehicle_script::Wheel| {
            w.id.as_deref() == Some(wheel.as_str())
        };
        script.wheels.iter().position(at).map_or(-1, |i| i as i32)
    }

    /// zombie.vehicles.VehiclePart.createSpotLight
    pub fn create_spot_light(&self, offset: [f32; 2], dist: f32, intensity: f32, dot: f32, f: i32) {
        let mut l = self.light.get().unwrap_or_default();
        l.offset = [offset[0], offset[1], 0.0];
        l.dist = dist;
        l.intensity = intensity;
        l.dot = dot;
        l.focusing = f;
        self.light.set(Some(l));
    }
    pub fn get_light_distance(&self) -> f32 {
        let at = self.condition.get() as f32 / 100.0;
        (self.light.get()).map_or(0.0, |l| pz_math::lerp(l.dist * 0.5, l.dist, at))
    }
    pub fn get_light_intensity(&self) -> f32 {
        let at = self.condition.get() as f32 / 100.0;
        (self.light.get()).map_or(0.0, |l| pz_math::lerp(l.intensity * 0.5, l.intensity, at))
    }
    pub fn get_light_focusing(&self) -> f32 {
        let c = self.condition.get() as f32 / 100.0;
        (self.light.get()).map_or(0.0, |_| (20 + (80.0 * (1.0 - c)) as i32) as f32)
    }
    pub fn set_light_active(&self, active: bool) {
        if let Some(mut l) = self.light.get() {
            l.active = active;
            self.light.set(Some(l));
        }
    }

    /// zombie.vehicles.VehiclePart.setCondition
    pub fn set_condition(&self, cx: &mut Cx, condition: i32) -> Result<(), Fail> {
        let condition = condition.clamp(0, 100);
        let owner = self.owner()?;
        let before = self.condition.get();
        if let Some(driver) = owner.get_driver_regardless_of_tow() {
            if before > 60 && condition < 60 && condition > 40 {
                cx.trigger("OnVehicleDamageTexture", std::slice::from_ref(&driver))?;
            }
            if before > 40 && condition < 40 {
                cx.trigger("OnVehicleDamageTexture", &[driver])?;
            }
        }
        self.condition.set(condition);
        if let Some(item) = self.get_inventory_item() {
            on_item(&item, |i| i.set_condition(condition))?;
        }
        owner.do_damage_overlay.set(true);
        if condition <= 0 && self.is_id("lightbar") {
            owner.set_lightbar_siren_mode(0);
        }
        if self.script(|p| p.id.as_deref() == Some("TrailerTrunk")) == Some(true) {
            let c = self.get_item_container().ok_or_else(npe)?;
            c.c.borrow_mut().capacity = condition.max(80);
        }
        Ok(())
    }
    /// zombie.vehicles.VehiclePart.damage
    pub fn damage(&self, cx: &mut Cx, amount: i32) -> Result<(), Fail> {
        if self.window.borrow().is_some() {
            self.damage_window(cx, amount)
        } else {
            self.set_condition(cx, self.condition.get() - amount)
        }
    }

    pub fn is_window_open(&self) -> bool {
        self.window.borrow().as_ref().is_some_and(|w| w.open.get())
    }
    /// zombie.vehicles.VehicleWindow.isHittable
    pub fn is_window_hittable(&self) -> bool {
        if self.condition.get() == 0 || self.is_window_open() {
            return false;
        }
        self.get_item_type().is_none() || self.item.borrow().is_some()
    }
    /// zombie.vehicles.VehicleWindow.hit
    pub fn hit_window(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.damage_window(cx, self.condition.get())?;
        self.set_condition(cx, 0)
    }
    /// zombie.vehicles.VehicleWindow.damage
    pub fn damage_window(&self, cx: &mut Cx, amount: i32) -> Result<(), Fail> {
        if amount <= 0 || !self.is_window_hittable() {
            return Ok(());
        }
        let v = self.owner()?;
        if v.alarmed.get() {
            v.trigger_alarm(cx)?;
        }
        self.set_condition(cx, self.condition.get() - amount)?;
        if self.condition.get() == 0 {
            if self.get_inventory_item().is_some() {
                self.set_inventory_item(cx, None, 0)?;
            }
            v.window_smashed(cx)?;
        }
        Ok(())
    }

    pub fn set_durability(&self, durability: f32) {
        if durability > 0.0 {
            self.durability.set(durability);
        }
    }

    /// zombie.vehicles.VehiclePart.repair
    pub fn repair(&self, cx: &mut Cx) -> Result<(), Fail> {
        let v = self.owner()?;
        let me = self.me.upgrade().ok_or_else(npe)?;
        let content_amount = self.get_container_content_amount();
        if self.is_inventory_item_uninstalled() {
            let types = self.get_item_type().unwrap_or_default();
            let i = cx.rand(|r| r.next(types.len() as i32))?;
            let item_type = types.get(i as usize).cloned().unwrap_or_default();
            if !item_type.is_empty() {
                if let Some(item) = cx.create_item(&item_type)? {
                    self.set_inventory_item(cx, Some(item.clone()), 0)?;
                    on_item(&item, |i| {
                        if i.max_capacity > 0 {
                            i.item_capacity = i.max_capacity as f32;
                        }
                    })?;
                    if let Some(f) = self.get_lua_function("init") {
                        cx.call_void(&f, &[ud(v.clone()), ud(me)])?;
                    }
                }
            }
        }
        if let Some(d) = &*self.door.borrow() {
            d.lock_broken.set(false);
        }
        if self.condition.get() != 100 {
            self.set_condition(cx, 100)?;
            if let Some(item) = self.get_inventory_item() {
                let skill = self.mechanic_skill_installer.get();
                self.do_inventory_item_stats(cx, Some(&item), skill)?;
            }
        }
        if self.is_container() && self.get_item_container().is_none() {
            let capacity = self.get_container_capacity()? as f32;
            if content_amount != capacity {
                self.set_container_content_amount(cx, capacity, false, false)?;
            }
        }
        if let Some(item) = self.get_inventory_item() {
            use crate::zombie::lua::item_uses::{current_uses_float, max_uses, set_current_uses};
            let drainable = read_item(&item, |i| Ok(i.item_type == ItemType::Drainable))?;
            if drainable && current_uses_float(cx.s, &item)? < 1.0 {
                let max = max_uses(cx.s, &item)?;
                set_current_uses(cx.s, &item, max)?;
            }
        }
        if self
            .get_id()
            .is_some_and(|id| id.eq_ignore_ascii_case("Engine"))
        {
            if let Some(script) = v.script() {
                let attraction = cx.sandbox_double("ZombieAttractionMultiplier")?;
                let loudness = (f64::from(script.engine_loudness) * attraction) as i32;
                v.set_engine_feature(100, loudness, script.engine_force as i32);
            }
        }
        v.update_part_stats(cx)?;
        v.update_bullet_stats(cx)
    }

    /// zombie.vehicles.VehiclePart.load, from the fields a save (or the spawner) holds: `item` and `container` become
    /// the values Lua shares.
    pub fn from_saved(
        vehicle: &Weak<VehicleObject>,
        p: &saved::VehiclePart,
    ) -> Result<Rc<Self>, Fail> {
        let o = VehiclePartObject::new(vehicle.clone());
        *o.part_id.borrow_mut() = Some(p.part_id.clone());
        o.created.set(p.created);
        o.last_updated.set(p.last_updated);
        if let Some(i) = &p.item {
            *o.item.borrow_mut() = Some(crate::zombie::lua::item_place::loose_item(i.clone())?);
        }
        if let Some(c) = &p.container {
            o.set_item_container(Some(MapContainerObject::new(c.clone(), Weak::new())));
        }
        *o.mod_data.borrow_mut() = p.mod_data.as_ref().map(|t| t.to_live());
        *o.saved_device.borrow_mut() = p.device_data.clone();
        o.light.set(p.light.as_ref().map(|l| VehicleLight {
            active: l.active,
            offset: [l.offset_x, l.offset_y, 0.0],
            intensity: l.intensity,
            dist: l.dist,
            focusing: l.focusing,
            ..VehicleLight::default()
        }));
        *o.door.borrow_mut() = p.door.map(|d| {
            Rc::new(VehicleDoor {
                open: Cell::new(d.open),
                locked: Cell::new(d.locked),
                lock_broken: Cell::new(d.lock_broken),
            })
        });
        *o.window.borrow_mut() = p.window.map(|w| {
            Rc::new(VehicleWindow {
                openable: Cell::new(false),
                open: Cell::new(w.open),
                open_delta: Cell::new(w.open_delta),
            })
        });
        o.condition.set(p.condition);
        o.wheel_friction.set(p.wheel_friction);
        o.mechanic_skill_installer.set(p.mechanic_skill_installer);
        o.suspension_compression.set(p.suspension_compression);
        o.suspension_damping.set(p.suspension_damping);
        *o.components.borrow_mut() = p.components.clone();
        Ok(o)
    }

    /// The fields zombie.vehicles.VehiclePart.save writes.
    pub fn to_saved(&self) -> Result<saved::VehiclePart, Fail> {
        let item = self.get_inventory_item();
        let item = item.map(|i| read_item(&i, |i| Ok(i.clone()))).transpose()?;
        let mod_data = match &*self.mod_data.borrow() {
            Some(t) if !t.borrow().is_empty() => Some(saved_table(t, None)),
            _ => None,
        };
        // the live device, or the saved one Lua never asked for
        let live = self.device.borrow().as_ref().map(|d| d.snapshot());
        let engine = self.is_id("Engine").then(|| {
            let e = self.vehicle.upgrade().map(|v| v.engine.saved());
            e.unwrap_or_default()
        });
        Ok(saved::VehiclePart {
            part_id: self.get_id().unwrap_or_default(),
            created: self.created.get(),
            last_updated: self.last_updated.get(),
            item,
            container: self.get_item_container().map(|c| c.c.borrow().clone()),
            mod_data,
            device_data: live.or_else(|| self.saved_device.borrow().clone()),
            light: self.light.get().map(|l| saved::VehicleLight {
                active: l.active,
                offset_x: l.offset[0],
                offset_y: l.offset[1],
                intensity: l.intensity,
                dist: l.dist,
                focusing: l.focusing,
            }),
            door: self.door.borrow().as_ref().map(|d| saved::VehicleDoor {
                open: d.open.get(),
                locked: d.locked.get(),
                lock_broken: d.lock_broken.get(),
            }),
            engine,
            window: self.window.borrow().as_ref().map(|w| saved::VehicleWindow {
                open: w.open.get(),
                open_delta: w.open_delta.get(),
            }),
            condition: self.condition.get(),
            wheel_friction: self.wheel_friction.get(),
            mechanic_skill_installer: self.mechanic_skill_installer.get(),
            suspension_compression: self.suspension_compression.get(),
            suspension_damping: self.suspension_damping.get(),
            components: self.components.borrow().clone(),
        })
    }
}
