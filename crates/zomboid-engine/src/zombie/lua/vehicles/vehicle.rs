//! zombie.vehicles.BaseVehicle as the live object Lua holds: its script, parts, passengers, creation and saving.
//! Ownership restructured: every field is its own cell (Lua functions of the parts call back into the vehicle), the
//! parts live in the vehicle, and what the original does to the physics library is queued (`BulletCall`).
//! NOT PORTED: the network sides, animals in trailers, the music events.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use super::engine::{EngineState, VehicleEngine};
use super::lights::LightbarLamps;
use super::part::{Item, VehicleDoor, VehiclePartObject, VehicleWindow};
use super::{BulletCall, Cx};
use crate::org::joml::matrix3f::Matrix3f;
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::iso_moving_object::IsoMovingObject;
use crate::zombie::lua::container_items::with_script_and_all;
use crate::zombie::lua::exposed_doors::as_player;
use crate::zombie::lua::exposed_item_container::MapContainerObject;
use crate::zombie::lua::exposed_methods::{npe, ud};
use crate::zombie::lua::exposer::{class_named, Fail};
use crate::zombie::lua::item_place::{loose_item, read_item};
use crate::zombie::lua::item_uses::current_uses_float;
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::scripting::objects::vehicle_script::{
    Anim, Passenger as ScriptPassenger, Position, SwitchSeat, VehicleScript,
};
use crate::zombie::vehicles::base_vehicle as saved;
use crate::zombie::vehicles::spawned_vehicle::{choose_alarm_sound, do_vehicle_color};
use crate::zombie::vehicles::vehicle_type::VehicleType;

/// An IsoGameCharacter as its Lua value (the session's player).
pub type Chr = Rc<dyn Userdata>;

/// zombie.vehicles.BaseVehicle.Passenger
#[derive(Clone, Default)]
pub struct Passenger {
    pub character: Option<Chr>,
    pub offset: Vector3f,
}

/// zombie.vehicles.BaseVehicle.WheelInfo
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelInfo {
    pub steering: f32,
    pub rotation: f32,
    pub skid_info: f32,
    pub suspension_length: f32,
}

/// zombie.vehicles.BaseVehicle.ModelInfo: one visible model of a part.
#[derive(Clone)]
pub struct ModelInfo {
    pub part: Rc<VehiclePartObject>,
    /// `scriptModel`: its index in the script part's models
    pub script_model: usize,
    /// the name of `modelScript`
    pub model_script: String,
    pub wheel_index: i32,
    /// The animation `playPartAnim` started on it: the clip, its `rate`, `animate`, `reverse`, and when (ms)
    pub anim: Option<(Anim, i64)>,
}

/// zombie.vehicles.VehicleParts: the parts in script order with the lookups `add` keeps.
#[derive(Clone, Default)]
pub struct Parts {
    pub parts: Vec<Rc<VehiclePartObject>>,
    pub by_id: HashMap<String, Rc<VehiclePartObject>>,
    pub battery: Option<Rc<VehiclePartObject>>,
    pub engine: Option<Rc<VehiclePartObject>>,
}

impl Parts {
    /// zombie.vehicles.VehicleParts.add
    fn add(&mut self, part: Rc<VehiclePartObject>) {
        let id = part.get_id();
        if let Some(id) = &id {
            if !id.trim().is_empty() && !self.by_id.contains_key(id) {
                self.by_id.insert(id.clone(), part.clone());
            }
        }
        match id.as_deref() {
            Some("Battery") => self.battery = Some(part.clone()),
            Some("Engine") => self.engine = Some(part.clone()),
            _ => {}
        }
        self.parts.push(part);
    }
}

/// zombie.vehicles.BaseVehicle
pub struct VehicleObject {
    pub me: Weak<VehicleObject>,
    pub moving: RefCell<IsoMovingObject>,
    pub vehicle_id: Cell<i16>,
    pub sql_id: Cell<i32>,
    /// `chunk`: its wx, wy
    pub chunk: Cell<Option<(i32, i32)>>,
    pub script_name: RefCell<String>,
    pub script: RefCell<Option<Rc<VehicleScript>>>,
    pub parts: RefCell<Parts>,
    /// The engine of the "Engine" part, or of `missingEnginePart`
    pub engine: VehicleEngine,
    pub models: RefCell<Vec<ModelInfo>>,
    pub passengers: RefCell<Vec<Passenger>>,
    /// `lights`: the parts with a light
    pub lights: RefCell<Vec<Rc<VehiclePartObject>>>,
    pub skin_index: Cell<i32>,
    pub created: Cell<bool>,
    pub loaded: Cell<bool>,
    pub added_to_world: Cell<bool>,
    pub removed_from_world: Cell<bool>,
    pub do_color: Cell<bool>,
    pub is_good_car: Cell<bool>,
    pub do_damage_overlay: Cell<bool>,
    /// `type`: the VehicleType's name
    pub vehicle_type: RefCell<String>,
    /// `specificDistributionId`
    pub specific_distribution: RefCell<Option<String>>,
    /// `respawnZone`
    pub zone: RefCell<String>,
    pub jni_transform: Cell<Transform>,
    pub jni_speed: Cell<f32>,
    pub jni_is_collide: Cell<bool>,
    pub jni_linear_velocity: Cell<Vector3f>,
    pub last_linear_velocity: Cell<Vector3f>,
    pub wheel_info: Cell<[WheelInfo; 4]>,
    pub saved_physics_z: Cell<f32>,
    pub saved_rot: Cell<Quaternionf>,
    pub poly: Cell<Option<super::geometry::Polys>>,
    /// `physics != null`, and CarController.isEnable
    pub physics: Cell<bool>,
    pub physics_enable: Cell<bool>,
    pub controller: super::car_controller::ControllerState,
    pub is_active: Cell<bool>,
    pub is_static: Cell<bool>,
    pub desire_physics_active: Cell<bool>,
    pub no_chunks_around: Cell<bool>,
    pub physic_active_check: Cell<i64>,
    pub constraint_changed_time: Cell<i64>,
    pub crash_at: Cell<i64>,
    pub front_end_durability: Cell<i32>,
    pub rear_end_durability: Cell<i32>,
    pub current_front_end_durability: Cell<i32>,
    pub current_rear_end_durability: Cell<i32>,
    pub key_id: Cell<i32>,
    pub key_spawned: Cell<i8>,
    pub attempted_key_drop: Cell<bool>,
    /// `animals` as the save has them; `lua::animals::trailer` keeps the live ones and writes them here
    pub animals: RefCell<Option<(i32, Vec<u8>)>>,
    pub key_is_on_door: Cell<bool>,
    pub hotwired: Cell<bool>,
    pub hotwired_broken: Cell<bool>,
    pub keys_in_ignition: Cell<bool>,
    /// `ignitionSwitch`'s first item (it holds one key)
    pub ignition_switch: RefCell<Vec<Item>>,
    pub keys_container_id: Cell<i32>,
    pub current_key: RefCell<Option<Item>>,
    pub rust: Cell<f32>,
    /// colorHue, colorSaturation, colorValue
    pub color: Cell<[f32; 3]>,
    pub blood_intensity: RefCell<BTreeMap<String, i8>>,
    pub mechanical_id: Cell<i32>,
    pub alarmed: Cell<bool>,
    pub alarm_start_time: Cell<f64>,
    pub alarm_sound: RefCell<Option<String>>,
    pub alarm_accumulator: Cell<f32>,
    pub alarm_sound_on: Cell<bool>,
    pub alarm_lights_on: Cell<bool>,
    pub alarm_world_sound_at: Cell<i64>,
    pub siren_start_time: Cell<f64>,
    pub headlights_on: Cell<bool>,
    pub stoplights_on: Cell<bool>,
    pub window_lights_on: Cell<bool>,
    pub sound_horn_on: Cell<bool>,
    pub sound_back_move_on: Cell<bool>,
    pub lightbar_lights_mode: Cell<i32>,
    /// LightbarLightsMode.startTime
    pub lightbar_lights_start: Cell<i64>,
    pub lightbar_siren_mode: Cell<i32>,
    pub lightbar_lamps: LightbarLamps,
    pub previously_entered: Cell<bool>,
    pub previously_moved: Cell<bool>,
    pub mechanic_ui_open: Cell<bool>,
    pub need_parts_update: Cell<bool>,
    pub mass: Cell<f32>,
    pub initial_mass: Cell<f32>,
    pub braking_force: Cell<f32>,
    pub base_quality: Cell<f32>,
    pub current_steering: Cell<f32>,
    pub is_braking: Cell<bool>,
    pub brake_between_updates_speed: Cell<f32>,
    pub breaking_slow_factor: Cell<f32>,
    pub max_speed: Cell<f32>,
    pub throttle: Cell<f32>,
    pub transmission_number: Cell<i32>,
    pub transmission_changed_at: Cell<i64>,
    pub regulator: Cell<bool>,
    pub regulator_speed: Cell<f32>,
    pub towing: RefCell<Weak<VehicleObject>>,
    pub towed_by: RefCell<Weak<VehicleObject>>,
    pub vehicle_towing_id: Cell<i32>,
    pub vehicle_towed_by_id: Cell<i32>,
    pub tow_attachment_self: RefCell<Option<String>>,
    pub tow_attachment_other: RefCell<Option<String>>,
    pub row_constraint_z_offset: Cell<f32>,
    pub constraint_towing: Cell<i32>,
    pub choosen_parts: RefCell<BTreeMap<String, String>>,
    pub begin_attach_trailer_ms: Cell<i64>,
    pub abandon_reattach_seconds: Cell<f32>,
    /// `impulsesFromHitObjects`: the impulse and where it hits, relative to the vehicle
    pub impulses: RefCell<Vec<[Vector3f; 2]>>,
    /// `impulsesFromSquishedBodies`, one per wheel
    pub squished: RefCell<[Option<[Vector3f; 2]>; 4]>,
    /// `pedestrianContacts`
    pub contacts: RefCell<super::pedestrians::Contacts>,
    /// `breakingObjectsList`
    pub breaking_list: RefCell<Vec<super::HitObject>>,
    pub sounds: super::sounds::Sounds,
    pub world_sound_at: Cell<i64>,
}

impl Userdata for VehicleObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.vehicles.BaseVehicle")
    }
    fn java_to_string(&self) -> String {
        super::java_name("zombie.vehicles.BaseVehicle", self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.load after `new BaseVehicle(cell)`, from the fields a save or the spawner holds;
    /// `loaded`: a save (its parts are kept, its script stays unset until `setScript`).
    pub fn from_saved(cx: &mut Cx, v: &saved::BaseVehicle, loaded: bool) -> Result<Rc<Self>, Fail> {
        let rot = Quaternionf::from_array(v.saved_rot);
        let mut transform = Transform::default();
        transform.set_rotation(&rot);
        let engine = VehicleEngine::default();
        if let Some(e) = v.parts.engine.and_then(|i| v.parts.parts[i].engine) {
            engine.load(e.running, e.loudness, e.quality, e.power);
        }
        let key = v.current_key.clone().map(loose_item).transpose()?;
        let o = Rc::new_cyclic(|me| VehicleObject {
            me: me.clone(),
            moving: RefCell::new(v.moving.clone()),
            vehicle_id: Cell::new(-1),
            sql_id: Cell::new(-1),
            chunk: Cell::new(None),
            script_name: RefCell::new(v.script_name.clone()),
            script: RefCell::new(None),
            parts: RefCell::default(),
            engine,
            models: RefCell::default(),
            passengers: RefCell::new(vec![Passenger::default()]),
            lights: RefCell::default(),
            skin_index: Cell::new(v.skin_index),
            created: Cell::new(v.created),
            loaded: Cell::new(loaded),
            added_to_world: Cell::new(false),
            removed_from_world: Cell::new(false),
            do_color: Cell::new(true),
            is_good_car: Cell::new(false),
            do_damage_overlay: Cell::new(v.do_damage_overlay),
            vehicle_type: RefCell::default(),
            specific_distribution: RefCell::default(),
            zone: RefCell::default(),
            jni_transform: Cell::new(transform),
            jni_speed: Cell::new(0.0),
            jni_is_collide: Cell::new(false),
            jni_linear_velocity: Cell::default(),
            last_linear_velocity: Cell::default(),
            wheel_info: Cell::default(),
            saved_physics_z: Cell::new(v.saved_physics_z),
            saved_rot: Cell::new(rot),
            poly: Cell::new(None),
            physics: Cell::new(false),
            physics_enable: Cell::new(false),
            controller: Default::default(),
            is_active: Cell::new(false),
            is_static: Cell::new(true),
            desire_physics_active: Cell::new(false),
            no_chunks_around: Cell::new(false),
            physic_active_check: Cell::new(-1),
            constraint_changed_time: Cell::new(-1),
            crash_at: Cell::new(i64::MIN / 2),
            front_end_durability: Cell::new(v.front_end_durability),
            rear_end_durability: Cell::new(v.rear_end_durability),
            current_front_end_durability: Cell::new(v.current_front_end_durability),
            current_rear_end_durability: Cell::new(v.current_rear_end_durability),
            key_id: Cell::new(v.key_id),
            key_spawned: Cell::new(v.key_spawned),
            attempted_key_drop: Cell::new(v.attempted_key_drop),
            animals: RefCell::new(v.animals.clone()),
            key_is_on_door: Cell::new(v.key_is_on_door),
            hotwired: Cell::new(v.hotwired),
            hotwired_broken: Cell::new(v.hotwired_broken),
            keys_in_ignition: Cell::new(v.keys_in_ignition),
            ignition_switch: RefCell::new(key.iter().cloned().collect()),
            keys_container_id: Cell::new(-1),
            current_key: RefCell::new(key),
            rust: Cell::new(v.rust),
            color: Cell::new([v.color_hue, v.color_saturation, v.color_value]),
            blood_intensity: RefCell::new(v.blood_intensity.clone()),
            mechanical_id: Cell::new(v.mechanical_id),
            alarmed: Cell::new(v.alarmed),
            alarm_start_time: Cell::new(v.vehicle_alarm.start_time),
            alarm_sound: RefCell::new(v.vehicle_alarm.chosen_sound.clone()),
            alarm_accumulator: Cell::new(0.0),
            alarm_sound_on: Cell::new(false),
            alarm_lights_on: Cell::new(false),
            alarm_world_sound_at: Cell::new(i64::MIN / 2),
            siren_start_time: Cell::new(v.siren_start_time),
            headlights_on: Cell::new(v.headlights_on),
            stoplights_on: Cell::new(false),
            window_lights_on: Cell::new(false),
            sound_horn_on: Cell::new(v.sound_horn_on),
            sound_back_move_on: Cell::new(v.sound_back_move_on),
            lightbar_lights_mode: Cell::new(v.lightbar_lights_mode),
            lightbar_lights_start: Cell::new(0),
            lightbar_siren_mode: Cell::new(v.lightbar_siren_mode),
            lightbar_lamps: LightbarLamps::default(),
            previously_entered: Cell::new(v.previously_entered),
            previously_moved: Cell::new(v.previously_moved),
            mechanic_ui_open: Cell::new(false),
            need_parts_update: Cell::new(false),
            mass: Cell::new(0.0),
            initial_mass: Cell::new(0.0),
            braking_force: Cell::new(0.0),
            base_quality: Cell::new(0.0),
            current_steering: Cell::new(0.0),
            is_braking: Cell::new(false),
            brake_between_updates_speed: Cell::new(0.0),
            breaking_slow_factor: Cell::new(0.0),
            max_speed: Cell::new(0.0),
            throttle: Cell::new(0.0),
            transmission_number: Cell::new(0),
            transmission_changed_at: Cell::new(i64::MIN / 2),
            regulator: Cell::new(false),
            regulator_speed: Cell::new(v.regulator_speed),
            towing: RefCell::new(Weak::new()),
            towed_by: RefCell::new(Weak::new()),
            vehicle_towing_id: Cell::new(v.vehicle_towing_id),
            vehicle_towed_by_id: Cell::new(v.vehicle_towed_by_id),
            tow_attachment_self: RefCell::new(v.tow_attachment_self.clone()),
            tow_attachment_other: RefCell::new(v.tow_attachment_other.clone()),
            row_constraint_z_offset: Cell::new(v.row_constraint_z_offset),
            constraint_towing: Cell::new(-1),
            choosen_parts: RefCell::default(),
            begin_attach_trailer_ms: Cell::new(0),
            abandon_reattach_seconds: Cell::new(0.0),
            impulses: RefCell::default(),
            squished: RefCell::default(),
            contacts: RefCell::default(),
            breaking_list: RefCell::default(),
            sounds: Default::default(),
            world_sound_at: Cell::new(i64::MIN / 2),
        });
        for p in &v.parts.parts {
            let part = VehiclePartObject::from_saved(&o.me, p)?;
            o.parts.borrow_mut().add(part);
        }
        if loaded {
            o.set_script(cx, &v.script_name)?;
        }
        Ok(o)
    }

    pub fn object(&self) -> Object {
        self.me.upgrade().map_or(Object::Nil, ud)
    }
    pub fn script(&self) -> Option<Rc<VehicleScript>> {
        self.script.borrow().clone()
    }
    pub fn need_script(&self) -> Result<Rc<VehicleScript>, Fail> {
        self.script().ok_or_else(npe)
    }
    pub fn part_list(&self) -> Vec<Rc<VehiclePartObject>> {
        self.parts.borrow().parts.clone()
    }
    pub fn get_part_by_id(&self, id: Option<&str>) -> Option<Rc<VehiclePartObject>> {
        self.parts.borrow().by_id.get(id?).cloned()
    }
    pub fn part(&self, id: &str) -> Option<Rc<VehiclePartObject>> {
        self.get_part_by_id(Some(id))
    }
    pub fn get_part_by_index(&self, i: i32) -> Option<Rc<VehiclePartObject>> {
        let parts = self.parts.borrow();
        parts.parts.get(usize::try_from(i).ok()?).cloned()
    }
    pub fn owns(&self, part: &Rc<VehiclePartObject>) -> bool {
        self.parts
            .borrow()
            .parts
            .iter()
            .any(|p| Rc::ptr_eq(p, part))
    }
    pub fn battery(&self) -> Option<Rc<VehiclePartObject>> {
        self.parts.borrow().battery.clone()
    }
    pub fn engine_part(&self) -> Option<Rc<VehiclePartObject>> {
        self.parts.borrow().engine.clone()
    }
    pub fn has_lightbar(&self) -> bool {
        self.part("lightbar").is_some()
    }
    /// zombie.vehicles.VehicleParts.getBatteryCharge
    pub fn get_battery_charge(&self, cx: &mut Cx) -> Result<f32, Fail> {
        use crate::zombie::inventory::inventory_item::ItemType;
        let Some(item) = self.battery().and_then(|b| b.get_inventory_item()) else {
            return Ok(0.0);
        };
        if read_item(&item, |i| Ok(i.item_type != ItemType::Drainable))? {
            return Ok(0.0);
        }
        current_uses_float(cx.s, &item)
    }

    /// zombie.vehicles.VehicleType.getTypeFromName of `type`. The table the spawner reads (`VehicleZoneDistribution`)
    /// is made once per session.
    pub fn vehicle_type(&self, cx: &mut Cx) -> Option<VehicleType> {
        cx.world().type_named(&self.vehicle_type.borrow())
    }

    pub fn is_burnt(&self) -> bool {
        self.script_name.borrow().contains("Burnt")
    }
    pub fn is_smashed(&self) -> bool {
        self.script_name.borrow().contains("Smashed")
    }

    /// zombie.vehicles.BaseVehicle.setScript(String)
    pub fn set_script(&self, cx: &mut Cx, name: &str) -> Result<(), Fail> {
        if name.trim().is_empty() {
            return Ok(());
        }
        *self.script_name.borrow_mut() = name.into();
        let had_script = self.script.borrow().is_some();
        let mut script = cx.vehicle_script(name)?;
        if script.is_none() {
            script = self.choose_random_script(cx)?;
        }
        *self.script.borrow_mut() = script.clone();
        self.models.borrow_mut().clear();
        if let Some(script) = &script {
            *self.script_name.borrow_mut() = script.get_full_name();
            let count = script.passengers.len();
            self.passengers
                .borrow_mut()
                .resize_with(count, Passenger::default);
            if !had_script && !self.loaded.get() {
                self.front_end_durability.set(99999);
                self.rear_end_durability.set(99999);
            }
            let front = self.front_end_durability.get().min(script.front_end_health);
            let rear = self.rear_end_durability.get().min(script.rear_end_health);
            self.front_end_durability.set(front);
            self.rear_end_durability.set(rear);
            self.current_front_end_durability.set(front);
            self.current_rear_end_durability.set(rear);
        }
        self.parts_set_script(cx, script.as_ref())?;
        if self.is_alarm_active(cx)? && !self.has_alarm() {
            self.on_alarm_stop();
        }
        if self.lightbar_lights_mode.get() > 0 && !self.has_lightbar() {
            self.lightbar_lights_mode.set(0);
        }
        if self.lightbar_siren_mode.get() > 0 && !self.has_lightbar() {
            self.lightbar_siren_mode.set(0);
        }
        if !self.loaded.get() || self.color.get() == [0.0; 3] {
            let hue = self.color.get()[0];
            let do_color = self.do_color.get();
            let c = cx.rand(|r| do_vehicle_color(do_color, script.as_deref(), hue, r))?;
            self.color.set(c);
        }
        self.choose_alarm_sound(cx)
    }

    /// zombie.vehicles.BaseVehicle.chooseRandomScript
    fn choose_random_script(&self, cx: &mut Cx) -> Result<Option<Rc<VehicleScript>>, Fail> {
        let client = client(cx.s)?;
        let all = &shared(&client)?.scripts.vehicles;
        if all.is_empty() {
            return Ok(None);
        }
        let (burnt, others): (Vec<_>, Vec<_>) = all.iter().partition(|s| s.wheels.is_empty());
        let no_parts = self.parts.borrow().parts.is_empty();
        let is_burnt = self.loaded.get() && no_parts || self.is_burnt();
        let from = if is_burnt && !burnt.is_empty() {
            burnt
        } else {
            others
        };
        if from.is_empty() {
            return Ok(None);
        }
        let i = cx.rand(|r| r.next(from.len() as i32))?;
        cx.vehicle_script(&from[i as usize].get_full_name())
    }

    /// zombie.vehicles.VehicleAlarm.chooseSound
    pub fn choose_alarm_sound(&self, cx: &mut Cx) -> Result<(), Fail> {
        let script = self.script();
        let mut chosen = self.alarm_sound.borrow().clone();
        cx.rand(|r| choose_alarm_sound(&mut chosen, script.as_deref(), r))?;
        *self.alarm_sound.borrow_mut() = chosen;
        Ok(())
    }

    /// zombie.vehicles.VehicleParts.setScript
    fn parts_set_script(
        &self,
        cx: &mut Cx,
        script: Option<&Rc<VehicleScript>>,
    ) -> Result<(), Fail> {
        let old = std::mem::take(&mut *self.parts.borrow_mut());
        let Some(script) = script else {
            return Ok(());
        };
        let mut parts = Parts::default();
        for (i, sp) in script.parts.iter().enumerate() {
            let id = sp.id.as_deref().ok_or_else(npe)?;
            let same = |p: &&Rc<VehiclePartObject>| {
                p.script(|s| s.id.as_deref() == Some(id)) == Some(true)
                    || p.part_id.borrow().as_deref() == Some(id)
            };
            let part = old.parts.iter().find(same).cloned();
            let part = part.unwrap_or_else(|| VehiclePartObject::new(self.me.clone()));
            *part.script_part.borrow_mut() = Some((script.clone(), i));
            *part.category.borrow_mut() = sp.category.clone();
            part.specific_item.set(sp.specific_item);
            part.set_durability(sp.durability);
            match &sp.container {
                Some(c) if c.content_type.is_none() => {
                    if part.get_item_container().is_none() {
                        let new = ItemContainer {
                            r#type: id.into(),
                            ..ItemContainer::default()
                        };
                        part.set_item_container(Some(MapContainerObject::new(new, Weak::new())));
                    }
                    if let Some(o) = part.get_item_container() {
                        o.c.borrow_mut().capacity = c.capacity;
                    }
                }
                _ => part.set_item_container(None),
            }
            if sp.door.is_none() {
                *part.door.borrow_mut() = None;
            } else if part.door.borrow().is_none() {
                *part.door.borrow_mut() = Some(Rc::new(VehicleDoor::default()));
            }
            match &sp.window {
                None => *part.window.borrow_mut() = None,
                Some(w) => {
                    let mut window = part.window.borrow_mut();
                    match &*window {
                        Some(o) => o.openable.set(w.openable),
                        None => {
                            *window = Some(Rc::new(VehicleWindow {
                                openable: Cell::new(w.openable),
                                open: Cell::new(false),
                                open_delta: Cell::new(0.0),
                            }))
                        }
                    }
                }
            }
            *part.parent.borrow_mut() = Weak::new();
            part.children.borrow_mut().clear();
            parts.add(part);
        }
        for (i, sp) in script.parts.iter().enumerate() {
            if let Some(parent) = sp.parent.as_ref().and_then(|p| parts.by_id.get(p)) {
                *parts.parts[i].parent.borrow_mut() = Rc::downgrade(parent);
                parent
                    .children
                    .borrow_mut()
                    .push(Rc::downgrade(&parts.parts[i]));
            }
        }
        *self.parts.borrow_mut() = parts;
        for part in self.part_list() {
            let item = part.get_inventory_item();
            part.set_inventory_item(cx, item, 0)?;
        }
        Ok(())
    }

    /// zombie.vehicles.VehicleParts.createParts
    pub fn create_parts(&self, cx: &mut Cx) -> Result<(), Fail> {
        for part in self.part_list() {
            let no_type = part.get_item_type().is_none_or(|t| t.is_empty());
            // isPartMissingUninstallableItem
            if part.created.get()
                && !no_type
                && part.get_inventory_item().is_none()
                && part.get_table(Some("install"))?.is_none()
            {
                part.created.set(false);
            }
            if no_type {
                *part.item.borrow_mut() = None;
            }
            if part.created.get() {
                continue;
            }
            part.created.set(true);
            match part.get_lua_function("create") {
                None => part.set_random_condition(cx, None)?,
                Some(f) => {
                    cx.call_void(&f, &[self.object(), ud(part.clone())])?;
                    if part.condition.get() == -1 {
                        part.set_random_condition(cx, None)?;
                    }
                }
            }
        }
        self.colour_world_lights()
    }

    /// zombie.vehicles.VehicleParts.initParts
    pub fn init_parts(&self, cx: &mut Cx) -> Result<(), Fail> {
        for part in self.part_list() {
            if let Some(f) = part.get_lua_function("init") {
                cx.call_void(&f, &[self.object(), ud(part.clone())])?;
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.isEngineWorking / isOperational: every part's Lua function of that name says true
    fn all_parts_say(&self, cx: &mut Cx, function: &str) -> Result<bool, Fail> {
        for part in self.part_list() {
            if let Some(f) = part.get_lua_function(function) {
                if !cx.call_true(&f, &[self.object(), ud(part.clone())])? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    pub fn is_engine_working(&self, cx: &mut Cx) -> Result<bool, Fail> {
        self.all_parts_say(cx, "checkEngine")
    }
    pub fn is_operational(&self, cx: &mut Cx) -> Result<bool, Fail> {
        self.all_parts_say(cx, "checkOperate")
    }

    /// zombie.vehicles.VehicleParts.updatePart
    pub fn update_part(&self, cx: &mut Cx, part: &Rc<VehiclePartObject>) -> Result<bool, Fail> {
        if let Some(device) = part.get_device_data() {
            crate::zombie::lua::radio_devices::update_signal_device(cx, part, &device)?;
        }
        let is_headlight = part.get_id().is_some_and(|id| id.contains("Headlight"));
        if part.light.get().is_some() && is_headlight {
            let on = self.headlights_on.get()
                && part.get_inventory_item().is_some()
                && self.get_battery_charge(cx)? > 0.0;
            part.set_light_active(on);
        }
        let Some(f) = part.get_lua_function("update") else {
            return Ok(false);
        };
        let hours = cx.world_age_hours() as f32;
        // GameTime.checkHours: -1 is now, a time ahead too
        let last = part.last_updated.get();
        let last = if last < 0.0 || last > hours {
            hours
        } else {
            last
        };
        part.last_updated.set(last);
        let elapsed = hours - last;
        if (elapsed * 60.0) as i32 <= 0 {
            return Ok(false);
        }
        part.last_updated.set(hours);
        let minutes = Object::Number(f64::from(elapsed * 60.0));
        cx.call_void(&f, &[self.object(), ud(part.clone()), minutes])?;
        Ok(true)
    }

    /// zombie.vehicles.BaseVehicle.updateParts
    pub fn update_parts(&self, cx: &mut Cx) -> Result<(), Fail> {
        let mut did = false;
        for part in self.part_list() {
            did |= self.update_part(cx, &part)?;
        }
        if did {
            self.brake_between_updates_speed.set(0.0);
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.drainBatteryUpdateHack
    pub fn drain_battery_update_hack(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.is_engine_running() {
            return Ok(());
        }
        for part in self.part_list() {
            let radio_on = part
                .get_device_data()
                .is_some_and(|d| d.data.borrow().is_turned_on);
            if radio_on || part.light.get().is_some_and(|l| l.active) {
                self.update_part(cx, &part)?;
            }
        }
        let modes = self.lightbar_lights_mode.get() > 0 || self.lightbar_siren_mode.get() > 0;
        if self.has_lightbar() && modes {
            if let Some(b) = self.battery() {
                self.update_part(cx, &b)?;
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.setModelVisible
    pub fn set_model_visible(
        &self,
        cx: &mut Cx,
        part: &Rc<VehiclePartObject>,
        model: usize,
        visible: bool,
    ) -> Result<(), Fail> {
        let is = |i: &ModelInfo| Rc::ptr_eq(&i.part, part) && i.script_model == model;
        let at = self.models.borrow().iter().position(is);
        if let Some(i) = at {
            if !visible {
                self.models.borrow_mut().remove(i);
            }
            return Ok(());
        }
        if !visible {
            return Ok(());
        }
        let Some(name) = model_script_name_for_part(cx, part, model)? else {
            return Ok(());
        };
        self.models.borrow_mut().push(ModelInfo {
            part: part.clone(),
            script_model: model,
            model_script: name,
            wheel_index: part.get_wheel_index(),
            anim: None,
        });
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.playPartAnim: the clip the host plays on the part's model
    pub fn play_part_anim(&self, cx: &Cx, part: &Rc<VehiclePartObject>, anim_id: &str) {
        let Some(anim) = part.get_anim_by_id(anim_id).filter(|_| self.owns(part)) else {
            return;
        };
        if anim.anim.as_ref().is_none_or(|a| a.trim().is_empty()) {
            return;
        }
        let now = cx.world().now_ms.get();
        let mut models = self.models.borrow_mut();
        if let Some(info) = models.iter_mut().find(|m| Rc::ptr_eq(&m.part, part)) {
            info.anim = Some((anim, now));
        }
    }

    // ---- passengers ----

    pub fn script_passenger<R>(
        &self,
        seat: i32,
        f: impl FnOnce(&ScriptPassenger) -> R,
    ) -> Option<R> {
        let script = self.script()?;
        script.passengers.get(usize::try_from(seat).ok()?).map(f)
    }
    pub fn get_max_passengers(&self) -> i32 {
        self.passengers.borrow().len() as i32
    }
    pub fn passenger(&self, seat: i32) -> Option<Passenger> {
        let p = self.passengers.borrow();
        p.get(usize::try_from(seat).ok()?).cloned()
    }
    pub fn get_character(&self, seat: i32) -> Option<Chr> {
        self.passenger(seat)?.character
    }
    /// zombie.vehicles.BaseVehicle.getSeat
    pub fn get_seat(&self, chr: Option<&Chr>) -> i32 {
        let same = |p: &Passenger| match (&p.character, chr) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let seats = self.passengers.borrow();
        seats.iter().position(same).map_or(-1, |i| i as i32)
    }
    /// zombie.vehicles.BaseVehicle.setPassenger
    pub fn set_passenger(&self, seat: i32, chr: Option<Chr>, offset: Vector3f) -> bool {
        if seat < 0 || seat >= self.get_max_passengers() {
            return false;
        }
        if seat == 0 {
            self.need_parts_update.set(true);
        }
        self.passengers.borrow_mut()[seat as usize] = Passenger {
            character: chr,
            offset,
        };
        true
    }
    pub fn clear_passenger(&self, seat: i32) -> bool {
        if seat < 0 || seat >= self.get_max_passengers() {
            return false;
        }
        self.passengers.borrow_mut()[seat as usize] = Passenger::default();
        true
    }
    pub fn get_driver(&self) -> Option<Chr> {
        self.get_character(0)
    }
    /// zombie.vehicles.BaseVehicle.getDriverRegardlessOfTow, as a Lua value
    pub fn get_driver_regardless_of_tow(&self) -> Option<Object> {
        let d = self.get_driver();
        let d = d.or_else(|| self.towed_by.borrow().upgrade()?.get_driver());
        d.map(Object::Userdata)
    }
    /// zombie.vehicles.BaseVehicle.isDriverGodMode
    pub fn is_driver_god_mode(&self) -> bool {
        // god mode needs Core.debug or a server: never in this session
        false
    }
    pub fn is_player_inside(&self) -> bool {
        self.passengers
            .borrow()
            .iter()
            .any(|p| p.character.is_some())
    }
    pub fn get_passenger_anim(&self, seat: i32, id: &str) -> Option<Anim> {
        let find = |p: &ScriptPassenger| {
            p.anims
                .iter()
                .find(|a| a.id.as_deref() == Some(id))
                .cloned()
        };
        self.script_passenger(seat, find).flatten()
    }
    pub fn get_passenger_position(&self, seat: i32, id: &str) -> Option<Position> {
        let find = |p: &ScriptPassenger| {
            let mut at = p.positions.iter();
            at.find(|a| a.id.as_deref() == Some(id)).cloned()
        };
        self.script_passenger(seat, find).flatten()
    }
    pub fn get_passenger_door(&self, seat: i32) -> Option<Rc<VehiclePartObject>> {
        let door = self.script_passenger(seat, |p| p.door.clone()).flatten();
        self.get_part_by_id(door.as_deref())
    }
    pub fn get_passenger_door2(&self, seat: i32) -> Option<Rc<VehiclePartObject>> {
        let door = self.script_passenger(seat, |p| p.door2.clone()).flatten();
        self.get_part_by_id(door.as_deref())
    }
    /// zombie.vehicles.BaseVehicle.getPartForSeatContainer
    pub fn get_part_for_seat_container(&self, seat: i32) -> Option<Rc<VehiclePartObject>> {
        if seat < 0 || seat >= self.get_max_passengers() {
            return None;
        }
        let parts = self.part_list();
        parts
            .into_iter()
            .find(|p| p.get_container_seat_number() == seat)
    }
    pub fn is_seat_installed(&self, seat: i32) -> bool {
        self.get_part_for_seat_container(seat)
            .is_some_and(|p| p.get_inventory_item().is_some())
    }
    /// zombie.vehicles.BaseVehicle.isSeatHoldingItems(VehiclePart)
    pub fn is_seat_holding_items(
        &self,
        cx: &mut Cx,
        part: Option<&Rc<VehiclePartObject>>,
    ) -> Result<bool, Fail> {
        let Some(c) = part.and_then(|p| p.get_item_container()) else {
            return Ok(false);
        };
        if c.c.borrow().items.is_empty() {
            return Ok(false);
        }
        let client = client(cx.s)?;
        let scripts = &shared(&client)?.scripts;
        let weight =
            crate::zombie::lua::exposed_player::container_contents_weight(scripts, &c.c.borrow())
                .map_err(|e| crate::zombie::lua::item_place::not_ported(&e))?;
        let capacity = part.map_or(0, |p| p.item_container_capacity()) as f32;
        Ok(weight * 4.0 > capacity)
    }
    pub fn is_seat_occupied(&self, cx: &mut Cx, seat: i32) -> Result<bool, Fail> {
        let part = self.get_part_for_seat_container(seat);
        Ok(self.is_seat_holding_items(cx, part.as_ref())? || self.get_character(seat).is_some())
    }
    /// zombie.vehicles.BaseVehicle.getSwitchSeat
    pub fn get_switch_seat(&self, from: i32, to: i32) -> Option<SwitchSeat> {
        let found = self.script_passenger(from, |p| {
            p.switch_seats.iter().find(|s| s.seat == to).cloned()
        });
        found.flatten().filter(|_| self.is_seat_installed(to))
    }
    /// zombie.vehicles.BaseVehicle.switchSeat
    pub fn switch_seat(&self, chr: &Chr, to: i32) {
        let from = self.get_seat(Some(chr));
        if from == -1 {
            return;
        }
        self.clear_passenger(from);
        let inside = self.get_passenger_position(to, "inside");
        let offset = inside.map(|p| p.offset).unwrap_or_default();
        self.set_passenger(to, Some(chr.clone()), offset);
    }

    /// zombie.vehicles.BaseVehicle.enter(int, IsoGameCharacter, Vector3f)
    pub fn enter_at(
        &self,
        cx: &mut Cx,
        seat: i32,
        chr: Option<&Chr>,
        offset: Vector3f,
    ) -> Result<bool, Fail> {
        let Some(chr) = chr else { return Ok(false) };
        let current = cx.world().player_vehicle.borrow().clone();
        if let Some(v) = current {
            if !v.exit(cx, Some(chr))? {
                return Ok(false);
            }
        }
        if !self.set_passenger(seat, Some(chr.clone()), offset) {
            return Ok(false);
        }
        *cx.world().player_vehicle.borrow_mut() = self.me.upgrade();
        Ok(true)
    }
    /// zombie.vehicles.BaseVehicle.enter(int, IsoGameCharacter)
    pub fn enter(&self, cx: &mut Cx, seat: i32, chr: Option<&Chr>) -> Result<bool, Fail> {
        if !self.is_seat_installed(seat) {
            return Ok(false);
        }
        match self.get_passenger_position(seat, "outside") {
            Some(p) => self.enter_at(cx, seat, chr, p.offset),
            None => Ok(false),
        }
    }
    /// zombie.vehicles.BaseVehicle.exit
    pub fn exit(&self, cx: &mut Cx, chr: Option<&Chr>) -> Result<bool, Fail> {
        let Some(chr) = chr else { return Ok(false) };
        let seat = self.get_seat(Some(chr));
        if seat == -1 || !self.clear_passenger(seat) {
            return Ok(false);
        }
        *cx.world().player_vehicle.borrow_mut() = None;
        if self.get_driver().is_none() && self.sound_horn_on.get() {
            self.sound_horn_on.set(false);
        }
        self.poly.set(None);
        Ok(true)
    }
    /// zombie.vehicles.BaseVehicle.setCharacterPosition
    pub fn set_character_position(
        &self,
        cx: &mut Cx,
        chr: &Chr,
        seat: i32,
        position_id: &str,
    ) -> Result<(), Fail> {
        let Some(position) = self.get_passenger_position(seat, position_id) else {
            return Ok(());
        };
        let there = self.get_character(seat);
        if there.is_some_and(|c| Rc::ptr_eq(&c, chr)) {
            self.passengers.borrow_mut()[seat as usize].offset = position.offset;
            return Ok(());
        }
        let mut at = self.get_passenger_position_world_pos(cx, position.offset)?;
        if let Some(area) = &position.area {
            let script = self.need_script()?;
            let area = script.areas.iter().find(|a| a.id.as_ref() == Some(area));
            let p = self.area_position_world_4_player_interact(cx, area.ok_or_else(npe)?)?;
            (at.x, at.y) = (p.x, p.y);
        }
        place_character(cx, chr, [at.x, at.y, at.z])
    }

    // ---- creation ----

    /// zombie.vehicles.BaseVehicle.setSkinIndex
    pub fn set_skin_index(&self, index: i32) {
        let count = self.script().map_or(0, |s| s.skins.len() as i32);
        if index >= 0 && index <= count {
            self.skin_index.set(index);
        }
    }

    /// zombie.vehicles.BaseVehicle.createPhysics
    pub fn create_physics(&self, cx: &mut Cx, spawn_swap: bool) -> Result<(), Fail> {
        if self.vehicle_id.get() == -1 {
            let id = {
                let w = cx.world();
                let mut log = w.log.borrow_mut();
                let mut ids = w.ids.borrow_mut();
                let id = ids.allocate_id(&mut log);
                if let Err(e) = ids.put(id) {
                    log.push(e);
                }
                id
            };
            self.vehicle_id.set(id);
        }
        if self.script().is_none() {
            let name = self.script_name.borrow().clone();
            self.set_script(cx, &name)?;
        }
        if !spawn_swap {
            cx.trigger("OnSpawnVehicleStart", &[self.object()])?;
        }
        if self.physics.get() {
            return Ok(());
        }
        let Some(script) = self.script() else {
            return Ok(());
        };
        if self.skin_index.get() == -1 {
            let i = cx.rand(|r| r.next(script.skins.len() as i32))?;
            self.set_skin_index(i);
        }
        let offset = cx.world().offset.get();
        let mut t = self.jni_transform.get();
        let (x, y, z) = self.xyz();
        let physics_z = self.saved_physics_z.get();
        t.origin = Vector3f::new(
            x - offset[0],
            if physics_z.is_nan() { z } else { physics_z },
            y - offset[1],
        );
        self.jni_transform.set(t);
        self.poly.set(None);
        self.new_car_controller(cx, &script);
        self.set_physics_active(cx, !self.is_waiting_to_reattach_towing_partner());
        self.saved_physics_z.set(f32::NAN);
        if !self.created.get() {
            self.created.set(true);
            let chance = match cx.sandbox_int("RecentlySurvivorVehicles")? {
                1 => 0,
                2 => 10,
                4 => 50,
                _ => 30,
            };
            if cx.rand(|r| r.next(100))? < chance {
                self.is_good_car.set(true);
            }
        }
        self.create_parts(cx)?;
        self.init_parts(cx)?;
        let lights = self.part_list();
        *self.lights.borrow_mut() = lights
            .into_iter()
            .filter(|p| p.light.get().is_some())
            .collect();
        self.max_speed.set(script.max_speed);
        self.initial_mass.set(script.mass);
        {
            let me = self.me.upgrade().ok_or_else(npe)?;
            let w = cx.world();
            let has = |l: &Vec<Rc<VehicleObject>>| l.iter().any(|v| Rc::ptr_eq(v, &me));
            if !has(&w.vehicles.borrow()) && !has(&w.add_vehicles.borrow()) {
                w.add_vehicles.borrow_mut().push(me);
            }
        }
        if !self.should_not_have_loot(cx) {
            self.randomize_containers(cx)?;
        }
        if self.engine.state.get() == EngineState::Running {
            self.engine_do_running(cx)?;
        }
        self.update_total_mass(cx)?;
        self.do_damage_overlay.set(true);
        self.update_part_stats(cx)?;
        let id = cx.rand(|r| r.next(100_000))?;
        self.mechanical_id.set(id);
        cx.trigger("OnSpawnVehicleEnd", &[self.object()])
    }

    /// zombie.core.physics.CarController.<init>: the vehicle into the physics world
    fn new_car_controller(&self, cx: &Cx, script: &VehicleScript) {
        let mut t = self.jni_transform.get();
        let (x, y, z) = self.xyz();
        let mut physics_z = self.saved_physics_z.get();
        if physics_z.is_nan() {
            let level = crate::zombie::core::math::pz_math::fastfloor(z) as f32 * 3.0 * 0.8164967;
            match script.wheels.first() {
                Some(wheel) => {
                    let model = script.models.first().map_or(0.0, |m| m.offset.y);
                    let wheel_bottom = model + wheel.offset.y - wheel.radius;
                    let chassis = script.center_of_mass_offset.y - script.extents.y / 2.0;
                    physics_z = level - wheel_bottom.min(chassis);
                }
                None => physics_z = z.max(level + 0.1),
            }
            t.origin.y = physics_z;
            self.jni_transform.set(t);
        }
        self.physics.set(true);
        self.physics_enable.set(false);
        self.controller.reset();
        cx.world().call(BulletCall::AddVehicle {
            id: self.vehicle_id.get(),
            at: [x, y, physics_z],
            rotation: self.saved_rot.get().to_array(),
            script: script.get_full_name(),
        });
        let (w, id) = (cx.world(), self.vehicle_id.get());
        w.call(BulletCall::SetStatic(id, self.is_static.get()));
        w.call(BulletCall::SetActive(id, self.is_active.get()));
    }

    /// zombie.vehicles.BaseVehicle.setPhysicsActive(boolean)
    pub fn set_physics_active(&self, cx: &Cx, active: bool) {
        self.set_physics_active_static(cx, active, true);
    }
    /// zombie.vehicles.BaseVehicle.setPhysicsActive(boolean, boolean)
    pub fn set_physics_active_static(&self, cx: &Cx, mut active: bool, set_static: bool) {
        self.desire_physics_active.set(active);
        if self.no_chunks_around.get() {
            active = false;
        }
        if !self.physics.get() || active == self.physics_enable.get() {
            return;
        }
        self.physics_enable.set(active);
        let (w, id) = (cx.world(), self.vehicle_id.get());
        if set_static && self.is_static.get() == active {
            w.call(BulletCall::SetStatic(id, !active));
            self.is_static.set(!active);
        }
        if self.is_active.get() != active {
            w.call(BulletCall::SetActive(id, active));
            self.is_active.set(active);
        }
        if active {
            self.physic_active_check.set(w.now_ms.get() + 3000);
        }
        if let Some(towed) = self.towing.borrow().upgrade() {
            towed.set_physics_active(cx, active);
        }
    }

    /// zombie.vehicles.BaseVehicle.addToWorld(boolean)
    pub fn add_to_world(&self, cx: &mut Cx, crashed: bool) -> Result<(), Fail> {
        if self.added_to_world.get() {
            let id = self.vehicle_id.get();
            let line = format!("added vehicle twice {} id={id}", self.java_to_string());
            cx.world().log.borrow_mut().push(line);
            return Ok(());
        }
        self.added_to_world.set(true);
        self.removed_from_world.set(false);
        self.create_physics(cx, false)?;
        // parts.addToWorld: the process items and the radios are not ported
        if self.lightbar_siren_mode.get() > 0 && self.siren_start_time.get() <= 0.0 {
            self.siren_start_time.set(cx.world_age_hours());
        }
        if self.engine_part().is_some() && self.engine.state.get() != EngineState::Idle {
            let idle = self
                .script()
                .map_or(1000.0, |s| f64::from(s.engine_idle_speed));
            self.engine.speed.set(idle);
        }
        if self.chunk.get().is_some()
            && !self.previously_entered.get()
            && !self.previously_moved.get()
            && !self.hotwired.get()
            && !self.is_burnt()
        {
            // ExceptionLogger.logException: the vehicle stays
            if let Err(e) = self.try_spawn_key(cx, crashed) {
                cx.world()
                    .log
                    .borrow_mut()
                    .push(format!("trySpawnKey: {e:?}"));
            }
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.removeFromWorld
    pub fn remove_from_world(&self, cx: &mut Cx) -> Result<(), Fail> {
        self.break_constraint(cx, false);
        if self.is_player_inside() || self.removed_from_world.get() {
            return Ok(());
        }
        self.removed_from_world.set(true);
        self.added_to_world.set(false);
        self.remove_sounds(cx);
        crate::zombie::lua::radio_devices::vehicle_gone(&cx.s.state, self);
        let (w, id) = (cx.world(), self.vehicle_id.get());
        if self.physics.get() {
            w.call(BulletCall::RemoveVehicle(id));
            self.physics.set(false);
        }
        if id != -1 {
            if let Err(e) = w.ids.borrow_mut().remove(id) {
                w.log.borrow_mut().push(e);
            }
        }
        let not_me = |v: &Rc<VehicleObject>| !std::ptr::eq(&**v, self);
        w.add_vehicles.borrow_mut().retain(not_me);
        w.vehicles.borrow_mut().retain(not_me);
        self.remove_world_lights();
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.permanentlyRemove
    pub fn permanently_remove(&self, cx: &mut Cx) -> Result<(), Fail> {
        for i in 0..self.get_max_passengers() {
            if let Some(chr) = self.get_character(i) {
                self.exit(cx, Some(&chr))?;
            }
        }
        self.break_constraint(cx, true);
        self.remove_from_world(cx)?;
        self.chunk.set(None);
        cx.world().deleted.borrow_mut().push(self.sql_id.get());
        Ok(())
    }

    /// The fields zombie.vehicles.BaseVehicle.save writes.
    pub fn to_saved(&self) -> Result<saved::BaseVehicle, Fail> {
        let t = self.jni_transform.get();
        let mut moving = self.moving.borrow().clone();
        // the position clamped into its square
        let d = 5.0e-4f32;
        let clamp = |v: f32| v.clamp(v.floor() + d, v.floor() + 1.0 - d);
        moving.x = clamp(moving.x);
        moving.y = clamp(moving.y);
        let mut parts = saved::VehicleParts::default();
        for p in self.part_list() {
            parts.add(p.to_saved()?);
        }
        let key = self.ignition_switch.borrow().first().cloned();
        let [color_hue, color_saturation, color_value] = self.color.get();
        Ok(saved::BaseVehicle {
            moving,
            saved_physics_z: t.origin.y,
            saved_rot: t.get_rotation().to_array(),
            script_name: self.script_name.borrow().clone(),
            skin_index: self.skin_index.get(),
            front_end_durability: self.front_end_durability.get(),
            rear_end_durability: self.rear_end_durability.get(),
            current_front_end_durability: self.current_front_end_durability.get(),
            current_rear_end_durability: self.current_rear_end_durability.get(),
            key_id: self.key_id.get(),
            key_spawned: self.key_spawned.get(),
            headlights_on: self.headlights_on.get(),
            created: self.created.get(),
            sound_horn_on: self.sound_horn_on.get(),
            sound_back_move_on: self.sound_back_move_on.get(),
            lightbar_lights_mode: self.lightbar_lights_mode.get(),
            lightbar_siren_mode: self.lightbar_siren_mode.get(),
            parts,
            key_is_on_door: self.key_is_on_door.get(),
            hotwired: self.hotwired.get(),
            hotwired_broken: self.hotwired_broken.get(),
            keys_in_ignition: self.keys_in_ignition.get(),
            rust: self.rust.get(),
            color_hue,
            color_saturation,
            color_value,
            mechanical_id: self.mechanical_id.get(),
            alarmed: self.alarmed.get(),
            vehicle_alarm: saved::VehicleAlarm {
                start_time: self.alarm_start_time.get(),
                chosen_sound: self.alarm_sound.borrow().clone(),
            },
            siren_start_time: self.siren_start_time.get(),
            current_key: key.map(|k| read_item(&k, |i| Ok(i.clone()))).transpose()?,
            blood_intensity: self.blood_intensity.borrow().clone(),
            vehicle_towing_id: self.vehicle_towing_id.get(),
            tow_attachment_self: self.tow_attachment_self.borrow().clone(),
            tow_attachment_other: self.tow_attachment_other.borrow().clone(),
            row_constraint_z_offset: self.row_constraint_z_offset.get(),
            regulator_speed: self.regulator_speed.get(),
            previously_entered: self.previously_entered.get(),
            previously_moved: self.previously_moved.get(),
            do_damage_overlay: self.do_damage_overlay.get(),
            vehicle_id: self.vehicle_id.get(),
            vehicle_towed_by_id: self.vehicle_towed_by_id.get(),
            attempted_key_drop: self.attempted_key_drop.get(),
            animals: self.animals.borrow().clone(),
        })
    }
}

/// `chr.setX`, `setY`, `setZ`: the session's player and the host's
pub fn place_character(cx: &Cx, chr: &Chr, at: [f32; 3]) -> Result<(), Fail> {
    let p = as_player(chr)?;
    let mut player = p.player.borrow_mut();
    let m = &mut player.character.moving;
    [m.x, m.y, m.z] = at;
    cx.world().player_moved.set(Some(at));
    Ok(())
}

/// The position of a character.
pub fn chr_xyz(chr: &Chr) -> Result<[f32; 3], Fail> {
    let p = as_player(chr)?;
    let p = p.player.borrow();
    let m = &p.character.moving;
    Ok([m.x, m.y, m.z])
}

/// zombie.vehicles.BaseVehicle.getModelScriptNameForPart
fn model_script_name_for_part(
    cx: &Cx,
    part: &Rc<VehiclePartObject>,
    model: usize,
) -> Result<Option<String>, Fail> {
    let m = part.script(|p| p.models.as_ref().and_then(|m| m.get(model)).cloned());
    let Some(m) = m.flatten() else {
        return Ok(None);
    };
    if m.file.is_some() {
        return Ok(m.file);
    }
    let Some(item) = part.get_inventory_item() else {
        return Ok(None);
    };
    let part_id = part.get_id().unwrap_or_default();
    let model_id = m.id.unwrap_or_default();
    with_script_and_all(cx.s, &item, |_, script, _| {
        // Item.vehiclePartModels: `VehiclePartModel = <part> <model of the part> <model script>`
        script
            .unported
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("vehiclepartmodel"))
            .filter_map(
                |(_, v)| match v.split_whitespace().collect::<Vec<_>>()[..] {
                    [p, m, script] => Some((p.to_owned(), m.to_owned(), script.to_owned())),
                    _ => None,
                },
            )
            .find(|(p, m, _)| p.eq_ignore_ascii_case(&part_id) && m.eq_ignore_ascii_case(&model_id))
            .map(|(_, _, script)| script)
    })
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.playCharacterAnim: the way the character looks. The host turns the player there at once
    /// (`snapDirection`); the sprite animation (`PlayAnimUnlooped`) moves nothing in a character with a model.
    pub fn play_character_anim(&self, cx: &Cx, anim: &Anim) {
        let mut angle = self.get_forward_vector();
        let a = anim.angle;
        if a.x * a.x + a.y * a.y + a.z * a.z != 0.0 {
            let [x, y, z] = [a.x, a.y, a.z].map(|v| f64::from(v).to_radians() as f32);
            angle = Matrix3f::rotation(&Quaternionf::rotation_xyz(x, y, z)).transform(&angle);
        }
        cx.world().player_facing.set(Some([angle.x, angle.z]));
    }
}
