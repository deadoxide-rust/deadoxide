//! zombie.vehicles.BaseVehicle: a car or trailer, as `vehicles.db` stores it.
use std::collections::{BTreeMap, HashMap};

use super::vehicle_part::{PartOwner, VehiclePart};
use crate::java_nio::{read_string, ByteBuffer};
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::{not_ported, InventoryItem, ItemFactory};
use crate::zombie::iso::iso_moving_object::IsoMovingObject;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::util::string_utils;

/// zombie.vehicles.VehicleParts: the parts in save order, with the lookups `add` keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehicleParts {
    pub parts: Vec<VehiclePart>,
    /// `partsById`: the first part with each non-blank id.
    pub parts_by_id: HashMap<String, usize>,
    /// The last part with id "Battery".
    pub battery: Option<usize>,
    /// The last part with id "Engine".
    pub engine: Option<usize>,
}

impl VehicleParts {
    /// zombie.vehicles.VehicleParts.add
    pub fn add(&mut self, part: VehiclePart) {
        let i = self.parts.len();
        let id = part.part_id.clone();
        self.parts.push(part);
        if !string_utils::is_null_or_whitespace(Some(&id)) && !self.parts_by_id.contains_key(&id) {
            self.parts_by_id.insert(id.clone(), i);
        }
        if id == "Battery" {
            self.battery = Some(i);
        }
        if id == "Engine" {
            self.engine = Some(i);
        }
    }
}

/// zombie.vehicles.VehicleAlarm, the saved fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehicleAlarm {
    /// World age in hours.
    pub start_time: f64,
    /// `StringUtils.discardNullOrWhitespace`
    pub chosen_sound: Option<String>,
}

/// zombie.vehicles.BaseVehicle, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseVehicle {
    pub moving: IsoMovingObject,
    /// Clamped to the floor the vehicle stands on: [level, level + 0.995] × 2.44949.
    pub saved_physics_z: f32,
    /// `savedRot` (x, y, z, w)
    pub saved_rot: [f32; 4],
    pub script_name: String,
    pub skin_index: i32,
    pub front_end_durability: i32,
    pub rear_end_durability: i32,
    pub current_front_end_durability: i32,
    pub current_rear_end_durability: i32,
    pub key_id: i32,
    pub key_spawned: i8,
    pub headlights_on: bool,
    pub created: bool,
    pub sound_horn_on: bool,
    pub sound_back_move_on: bool,
    /// `LightbarLightsMode.set`: clamped to [0, 3].
    pub lightbar_lights_mode: i32,
    /// `LightbarSirenMode.set`: clamped to [0, 3]; a broken "lightbar" part sets it to 0.
    pub lightbar_siren_mode: i32,
    pub parts: VehicleParts,
    pub key_is_on_door: bool,
    pub hotwired: bool,
    pub hotwired_broken: bool,
    pub keys_in_ignition: bool,
    pub rust: f32,
    pub color_hue: f32,
    pub color_saturation: f32,
    pub color_value: f32,
    pub mechanical_id: i32,
    pub alarmed: bool,
    pub vehicle_alarm: VehicleAlarm,
    pub siren_start_time: f64,
    /// `setCurrentKey`: also the one item of the ignition switch container.
    pub current_key: Option<InventoryItem>,
    /// `bloodIntensity` (a HashMap in the original; ordered here).
    pub blood_intensity: BTreeMap<String, i8>,
    /// -1 when not towing.
    pub vehicle_towing_id: i32,
    pub tow_attachment_self: Option<String>,
    pub tow_attachment_other: Option<String>,
    pub row_constraint_z_offset: f32,
    pub regulator_speed: f32,
    pub previously_entered: bool,
    pub previously_moved: bool,
    pub do_damage_overlay: bool,
    /// The short of VehicleIDMap the vehicle had (-1: none); `load` in the original drops it.
    pub vehicle_id: i16,
    /// -1 when not towed.
    pub vehicle_towed_by_id: i32,
    pub attempted_key_drop: bool,
    /// The animals of a trailer: the save's version, then their number and each `IsoAnimal.save` as bytes. The live
    /// animals own them while the session has the vehicle.
    pub animals: Option<(i32, Vec<u8>)>,
}

/// BaseVehicle.load: the height of the physics on the level the vehicle is on
pub fn loaded_physics_z(physics_z: f32, z: f32) -> f32 {
    let level = pz_math::fastfloor(z) as f32;
    pz_math::clamp(physics_z, level * 2.44949, (level + 0.995) * 2.44949)
}

impl BaseVehicle {
    /// zombie.vehicles.BaseVehicle.load (with IsoMovingObject.load first; not a debug save). The random key id and
    /// rust of the constructor are overwritten by the save. Animals in trailers are not ported.
    pub fn load(
        b: &mut ByteBuffer,
        world_version: i32,
        factory: &dyn ItemFactory,
    ) -> Result<Self, String> {
        let moving = IsoMovingObject::load(b, world_version)?;
        let physics_z = b.get_float()?;
        let saved_physics_z = loaded_physics_z(physics_z, moving.z);
        let saved_rot = [
            b.get_float()?,
            b.get_float()?,
            b.get_float()?,
            b.get_float()?,
        ];
        let script_name = read_string(b)?;
        let skin_index = b.get_int()?;
        let is_engine_running = b.get()? != 0;
        let front_end_durability = b.get_int()?;
        let rear_end_durability = b.get_int()?;
        let current_front_end_durability = b.get_int()?;
        let current_rear_end_durability = b.get_int()?;
        let engine_loudness = b.get_int()?;
        let engine_quality = b.get_int()?.clamp(0, 100);
        let key_id = b.get_int()?;
        let key_spawned = b.get()?;
        let headlights_on = b.get()? != 0;
        let created = b.get()? != 0;
        let sound_horn_on = b.get()? != 0;
        let sound_back_move_on = b.get()? != 0;
        let mode = |v: i8| i32::from(v).clamp(0, 3);
        let lightbar_lights_mode = mode(b.get()?);
        let mut lightbar_siren_mode = mode(b.get()?);
        let part_count = b.get_short()?;
        let mut parts = VehicleParts::default();
        let mut do_damage_overlay = false;
        for _ in 0..part_count {
            let mut owner = PartOwner {
                lightbar_siren_mode: &mut lightbar_siren_mode,
                do_damage_overlay: &mut do_damage_overlay,
            };
            parts.add(VehiclePart::load(b, world_version, factory, &mut owner)?);
        }
        let key_is_on_door = b.get()? != 0;
        let hotwired = b.get()? != 0;
        let hotwired_broken = b.get()? != 0;
        let keys_in_ignition = b.get()? != 0;
        let rust = b.get_float()?;
        let color_hue = b.get_float()?;
        let color_saturation = b.get_float()?;
        let color_value = b.get_float()?;
        let engine_power = b.get_int()?;
        if let Some(e) = parts.engine.and_then(|i| parts.parts[i].engine.as_mut()) {
            e.load(
                is_engine_running,
                engine_loudness,
                engine_quality,
                engine_power,
            );
        }
        let vehicle_id = b.get_short()?;
        if world_version < 229 {
            let _count = read_string(b)?;
        }
        let mechanical_id = b.get_int()?;
        let alarmed = b.get()? != 0;
        let mut vehicle_alarm = VehicleAlarm::default();
        if world_version >= 229 {
            vehicle_alarm.start_time = b.get_double()?;
            let sound = read_string(b)?;
            vehicle_alarm.chosen_sound =
                (!string_utils::is_null_or_whitespace(Some(&sound))).then_some(sound);
        }
        let siren_start_time = b.get_double()?;
        let current_key = if b.get()? != 0 {
            match InventoryItem::load_item(b, world_version, factory) {
                Ok(k) => k,
                Err(e) if e.starts_with("not ported") => return Err(e),
                // DebugType.General.printException: no key, reading goes on where the throw left the buffer.
                Err(_) => None,
            }
        } else {
            None
        };
        let count = b.get()?;
        let mut blood_intensity = BTreeMap::new();
        for _ in 0..count {
            let id = read_string(b)?;
            blood_intensity.insert(id, b.get()?);
        }
        let mut vehicle_towing_id = -1;
        let mut tow_attachment_self = None;
        let mut tow_attachment_other = None;
        let mut row_constraint_z_offset = 0.0;
        if b.get()? != 0 {
            vehicle_towing_id = b.get_int()?;
            tow_attachment_self = Some(read_string(b)?);
            tow_attachment_other = Some(read_string(b)?);
            row_constraint_z_offset = b.get_float()?;
        }
        let vehicle_towed_by_id = if world_version >= 250 {
            b.get_int()?
        } else {
            -1
        };
        let regulator_speed = b.get_float()?;
        let previously_entered = b.get()? != 0;
        let previously_moved = world_version >= 196 && b.get()? != 0;
        let attempted_key_drop = world_version >= 251 && b.get()? != 0;
        let size = if world_version >= 212 {
            b.get_int()?
        } else {
            0
        };
        let mut animals = None;
        if b.get()? != 0 {
            let Some(size) = usize::try_from(size - 1).ok().filter(|v| *v > 0) else {
                return Err(not_ported("animals in vehicles saved without their size"));
            };
            animals = Some((world_version, b.get_bytes(size)?.to_vec()));
        }
        Ok(BaseVehicle {
            moving,
            saved_physics_z,
            saved_rot,
            script_name,
            skin_index,
            front_end_durability,
            rear_end_durability,
            current_front_end_durability,
            current_rear_end_durability,
            key_id,
            key_spawned,
            headlights_on,
            created,
            sound_horn_on,
            sound_back_move_on,
            lightbar_lights_mode,
            lightbar_siren_mode,
            parts,
            key_is_on_door,
            hotwired,
            hotwired_broken,
            keys_in_ignition,
            rust,
            color_hue,
            color_saturation,
            color_value,
            mechanical_id,
            alarmed,
            vehicle_alarm,
            siren_start_time,
            current_key,
            blood_intensity,
            vehicle_towing_id,
            tow_attachment_self,
            tow_attachment_other,
            row_constraint_z_offset,
            regulator_speed,
            previously_entered,
            previously_moved,
            do_damage_overlay,
            vehicle_id,
            vehicle_towed_by_id,
            attempted_key_drop,
            animals,
        })
    }
}

/// The Textures of a zombie.scripting.objects.VehicleScript.Skin (`textureData` and the ones after it; None is null).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinTextures<T> {
    pub data: Option<T>,
    pub mask: Option<T>,
    pub damage1_overlay: Option<T>,
    pub damage1_shell: Option<T>,
    pub damage2_overlay: Option<T>,
    pub damage2_shell: Option<T>,
    pub lights: Option<T>,
    pub rust: Option<T>,
    pub shadow: Option<T>,
}

/// zombie.vehicles.BaseVehicle.LoadVehicleTextures(VehicleScript): the textures of each skin, after
/// `copyMissingFrom(script.getTextures())` on a copy of it (the scripts are shared: the names it fills in are not
/// written back). With SystemDisabler.doVehiclesWithoutTextures only skin 0 loads, on the placeholder textures.
/// `get` is Texture.getSharedTexture(name, flags).
pub fn load_vehicle_textures<T>(
    script: &VehicleScript,
    do_vehicles_without_textures: bool,
    get: &mut dyn FnMut(&str, i32) -> Option<T>,
) -> Vec<SkinTextures<T>> {
    if do_vehicles_without_textures {
        let mut load = |name: &str| load_vehicle_texture(Some(name), VEHICLE_FLAGS, get);
        return script
            .skins
            .first()
            .map(|skin| SkinTextures {
                data: load(skin.texture.as_deref().unwrap_or_default()),
                mask: load("vehicles_placeholder_mask"),
                damage1_overlay: load("vehicles_placeholder_damage1overlay"),
                damage1_shell: load("vehicles_placeholder_damage1shell"),
                damage2_overlay: load("vehicles_placeholder_damage2overlay"),
                damage2_shell: load("vehicles_placeholder_damage2shell"),
                lights: load("vehicles_placeholder_lights"),
                rust: load("vehicles_placeholder_rust"),
                shadow: None,
            })
            .into_iter()
            .collect();
    }
    script
        .skins
        .iter()
        .map(|skin| {
            let mut skin = skin.clone();
            skin.copy_missing_from(&script.textures);
            let mut load =
                |name: &Option<String>, flags| load_vehicle_texture(name.as_deref(), flags, get);
            // struct fields are evaluated in this order, the original's
            SkinTextures {
                data: load(&skin.texture, VEHICLE_FLAGS),
                mask: load(&skin.texture_mask, 256),
                damage1_overlay: load(&skin.texture_damage1_overlay, VEHICLE_FLAGS),
                damage1_shell: load(&skin.texture_damage1_shell, VEHICLE_FLAGS),
                damage2_overlay: load(&skin.texture_damage2_overlay, VEHICLE_FLAGS),
                damage2_shell: load(&skin.texture_damage2_shell, VEHICLE_FLAGS),
                lights: load(&skin.texture_lights, VEHICLE_FLAGS),
                rust: load(&skin.texture_rust, VEHICLE_FLAGS),
                shadow: load(&skin.texture_shadow, VEHICLE_FLAGS),
            }
        })
        .collect()
}

/// LoadVehicleTexture(String)'s flags: `(TextureID.useCompression ? 4 : 0) | 256`; `useCompression` is true.
const VEHICLE_FLAGS: i32 = 4 | 256;

/// zombie.vehicles.BaseVehicle.LoadVehicleTexture(String, int): null for a blank name.
fn load_vehicle_texture<T>(
    name: Option<&str>,
    flags: i32,
    get: &mut dyn FnMut(&str, i32) -> Option<T>,
) -> Option<T> {
    if string_utils::is_null_or_whitespace(name) {
        return None;
    }
    get(
        &format!("media/textures/{}.png", name.unwrap_or_default()),
        flags,
    )
}
