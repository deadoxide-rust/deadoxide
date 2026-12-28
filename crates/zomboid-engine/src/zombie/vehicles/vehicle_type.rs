//! zombie.vehicles.VehicleType: which cars a parking zone spawns, from the Lua table `VehicleZoneDistribution`.
use std::collections::HashMap;

use crate::java::JavaRandom;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl as T;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, R};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// zombie.vehicles.VehicleType.VehicleTypeDefinition
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleTypeDefinition {
    pub vehicle_type: String,
    pub index: i32,
    pub spawn_chance: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VehicleType {
    pub vehicles_definition: Vec<VehicleTypeDefinition>,
    pub chance_to_spawn_normal: i32,
    pub chance_to_spawn_burnt: i32,
    pub spawn_rate: i32,
    pub chance_of_over_car: i32,
    pub random_angle: bool,
    pub base_vehicle_quality: f32,
    pub name: String,
    pub chance_to_spawn_key: i32,
    pub chance_to_part_damage: i32,
    pub is_special_car: bool,
    pub is_burnt_car: bool,
    pub chance_to_spawn_special: i32,
    pub force_spawn: bool,
}

/// VehicleType.vehicles and VehicleType.specialVehicles.
#[derive(Clone, Debug, Default)]
pub struct VehicleTypes {
    pub vehicles: HashMap<String, VehicleType>,
    /// The names, in the order of the Lua table
    pub special_vehicles: Vec<String>,
    /// What the original prints while it reads the table
    pub log: Vec<String>,
}

impl VehicleType {
    /// zombie.vehicles.VehicleType.<init>(String): the field initialisers.
    pub fn new(name: &str) -> Self {
        VehicleType {
            vehicles_definition: Vec::new(),
            chance_to_spawn_normal: 80,
            chance_to_spawn_burnt: 0,
            spawn_rate: 16,
            chance_of_over_car: 0,
            random_angle: false,
            base_vehicle_quality: 1.0,
            name: name.to_string(),
            chance_to_spawn_key: 70,
            chance_to_part_damage: 0,
            is_special_car: false,
            is_burnt_car: false,
            chance_to_spawn_special: 5,
            force_spawn: false,
        }
    }

    /// zombie.vehicles.VehicleType.getRandomBaseVehicleQuality
    pub fn get_random_base_vehicle_quality<J: JavaRandom>(
        &self,
        rand: &mut RandAbstract<J>,
    ) -> f32 {
        rand.next_float(
            self.base_vehicle_quality - 0.1,
            self.base_vehicle_quality + 0.1,
        )
    }
}

fn table(o: Object) -> R<TableRef> {
    match o {
        Object::Table(t) => Ok(t),
        Object::Nil => Err(Throwable::Java {
            class: "java.lang.NullPointerException",
            message: None,
        }),
        o => Err(Throwable::class_cast(
            &o,
            "se.krka.kahlua.j2se.KahluaTableImpl",
        )),
    }
}

impl VehicleTypes {
    /// zombie.vehicles.VehicleType.initNormal. The warnings about unknown scripts stay in `log`.
    pub fn init(env: &TableRef, has_script: &dyn Fn(&str) -> bool) -> R<VehicleTypes> {
        let mut out = VehicleTypes::default();
        let distribution = table(T::rawget(env, &Object::str("VehicleZoneDistribution"))?)?;
        for (key, zone) in T::iterate_snapshot(&distribution) {
            let zone_type = key.java_to_string();
            let mut ty = VehicleType::new(&zone_type);
            let zone = table(zone)?;
            let vehicles_in_zone = table(T::rawget(&zone, &Object::str("vehicles"))?)?;
            for (key, definition) in T::iterate_snapshot(&vehicles_in_zone) {
                let car_type = key.java_to_string();
                if !has_script(&car_type) {
                    out.log
                        .push(format!("vehicle type \"{car_type}\" doesn't exist"));
                }
                let definition = table(definition)?;
                ty.vehicles_definition.push(VehicleTypeDefinition {
                    vehicle_type: car_type,
                    index: T::rawget_int_of(&definition, "index")?,
                    spawn_chance: T::rawget_float(&definition, "spawnChance")?,
                });
            }
            let mut chance_summ = 0.0f32;
            for d in &ty.vehicles_definition {
                chance_summ += d.spawn_chance;
            }
            chance_summ = 100.0 / chance_summ;
            for d in &mut ty.vehicles_definition {
                d.spawn_chance *= chance_summ;
            }
            // `delegate.containsKey(name)` guards each of these
            let has =
                |name: &str| -> R<bool> { Ok(!T::rawget(&zone, &Object::str(name))?.is_nil()) };
            for (name, field) in [
                ("chanceToPartDamage", &mut ty.chance_to_part_damage),
                ("chanceToSpawnNormal", &mut ty.chance_to_spawn_normal),
                ("chanceToSpawnSpecial", &mut ty.chance_to_spawn_special),
                ("chanceOfOverCar", &mut ty.chance_of_over_car),
                ("spawnRate", &mut ty.spawn_rate),
                ("chanceToSpawnKey", &mut ty.chance_to_spawn_key),
                ("chanceToSpawnBurnt", &mut ty.chance_to_spawn_burnt),
            ] {
                if has(name)? {
                    *field = T::rawget_int_of(&zone, name)?;
                }
            }
            for (name, field) in [
                ("specialCar", &mut ty.is_special_car),
                ("burntCar", &mut ty.is_burnt_car),
                ("randomAngle", &mut ty.random_angle),
                ("forceSpawn", &mut ty.force_spawn),
            ] {
                if has(name)? {
                    *field = T::rawget_bool(&zone, name)?;
                }
            }
            if has("baseVehicleQuality")? {
                ty.base_vehicle_quality = T::rawget_float(&zone, "baseVehicleQuality")?;
            }
            if ty.is_special_car {
                out.special_vehicles.push(zone_type.clone());
            }
            out.vehicles.insert(zone_type, ty);
        }
        Ok(out)
    }

    /// zombie.vehicles.VehicleType.hasTypeForZone
    pub fn has_type_for_zone(&self, zone_name: &str) -> bool {
        self.vehicles.contains_key(&zone_name.to_lowercase())
    }

    /// zombie.vehicles.VehicleType.getRandomVehicleType(String, Boolean). The original reads fields of a null type
    /// (an exception) where a named zone is missing from the table; None here.
    pub fn get_random_vehicle_type<J: JavaRandom>(
        &self,
        zone_name: &str,
        do_normal_when_specific: bool,
        rand: &mut RandAbstract<J>,
    ) -> Option<&VehicleType> {
        let zone_name = zone_name.to_lowercase();
        let mut ty = self.vehicles.get(&zone_name)?;
        let burnt = |rand: &mut RandAbstract<J>| {
            self.vehicles.get(if rand.next(100) < 80 {
                "normalburnt"
            } else {
                "specialburnt"
            })
        };
        if rand.next(100) < ty.chance_to_spawn_burnt {
            return burnt(rand);
        }
        if do_normal_when_specific
            && ty.is_special_car
            && rand.next(100) < ty.chance_to_spawn_normal
        {
            ty = self.vehicles.get("parkingstall")?;
        }
        if !ty.is_burnt_car && !ty.is_special_car && rand.next(100) < ty.chance_to_spawn_special {
            // PZArrayUtil.pickRandom
            if self.special_vehicles.is_empty() {
                return None;
            }
            let i = rand.next(self.special_vehicles.len() as i32) as usize;
            ty = self.vehicles.get(&self.special_vehicles[i])?;
        }
        if ty.is_burnt_car {
            return burnt(rand);
        }
        Some(ty)
    }

    /// zombie.vehicles.VehicleType.getTypeFromName
    pub fn get_type_from_name(&self, name: &str) -> Option<&VehicleType> {
        self.vehicles.get(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java;

    #[test]
    fn a_burnt_zone_gives_a_burnt_type_and_an_unknown_one_none() {
        let mut t = VehicleTypes::default();
        for name in ["normalburnt", "specialburnt"] {
            let mut v = VehicleType::new(name);
            v.is_burnt_car = true;
            t.vehicles.insert(name.into(), v);
        }
        let mut rand = RandAbstract::new(java::Random::new(5));
        assert_eq!(t.get_random_vehicle_type("nowhere", true, &mut rand), None);
        assert_eq!(rand.id(), 0);
        let v = t.get_random_vehicle_type("NormalBurnt", true, &mut rand);
        assert!(v.is_some_and(|v| v.name.ends_with("burnt")));
    }
}
