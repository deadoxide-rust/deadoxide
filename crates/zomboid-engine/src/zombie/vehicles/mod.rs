//! Package `zombie.vehicles`: cars and trailers as a save stores them (`vehicles.db`).
pub mod base_vehicle;
pub mod clipper;
pub mod clipper_offset;
pub mod door_obstruction;
pub mod engine_rpm_data;
pub mod quadrangles_intersection;
pub mod spawned_vehicle;
pub mod vehicle_db_helper;
pub mod vehicle_engine_rpm;
pub mod vehicle_id_map;
pub mod vehicle_part;
pub mod vehicle_save;
pub mod vehicle_type;
pub mod vehicles_db2;

use crate::zombie::scripting::objects::vehicle_script::VehicleScript;

/// zombie.scripting.ScriptManager.getVehicle: a name without a module is looked for in "Base".
pub fn vehicle_script_of<'a>(
    scripts: &'a [VehicleScript],
    name: &str,
) -> Option<&'a VehicleScript> {
    let (module, name) = name.split_once('.').unwrap_or(("Base", name));
    let mut scripts = scripts.iter();
    scripts.find(|s| s.module == module && s.name.as_deref() == Some(name))
}
