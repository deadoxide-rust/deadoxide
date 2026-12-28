//! zombie.vehicles.BaseVehicle.save and zombie.vehicles.VehiclePart.save: the bytes a row of `vehicles.db` holds.
use super::base_vehicle::BaseVehicle;
use super::vehicle_part::VehiclePart;
use super::vehicles_db2::FACTORY_VEHICLE_CLASS_ID;
use crate::java::hash_map_order;
use crate::java_nio::{write_string, ByteBufferWriter};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemFactory};

fn flag(w: &mut ByteBufferWriter, v: bool) {
    w.put(i8::from(v));
}

/// InventoryItem.saveWithSize(ByteBuffer, boolean) after the byte that says there is one
fn save_item(
    w: &mut ByteBufferWriter,
    item: Option<&InventoryItem>,
    factory: &dyn ItemFactory,
) -> Result<(), String> {
    flag(w, item.is_some());
    if let Some(item) = item {
        w.put_bytes(&item.save_changed(factory)?);
    }
    Ok(())
}

impl VehiclePart {
    /// zombie.vehicles.VehiclePart.save: `not_written` names the items of its container that no writer covers.
    pub fn save(
        &self,
        w: &mut ByteBufferWriter,
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<(), String> {
        write_string(w, Some(&self.part_id));
        flag(w, self.created);
        w.put_float(self.last_updated);
        save_item(w, self.item.as_ref(), factory)?;
        flag(w, self.container.is_some());
        if let Some(c) = &self.container {
            w.put_bytes(&c.save_items(factory, not_written)?.0);
        }
        let mod_data = self.mod_data.as_ref().filter(|t| !t.entries.is_empty());
        flag(w, mod_data.is_some());
        if let Some(t) = mod_data {
            t.save(w);
        }
        flag(w, self.device_data.is_some());
        if let Some(d) = &self.device_data {
            d.save(w);
        }
        flag(w, self.light.is_some());
        if let Some(l) = &self.light {
            // zombie.vehicles.VehicleLight.save
            flag(w, l.active);
            w.put_float(l.offset_x);
            w.put_float(l.offset_y);
            w.put_float(l.intensity);
            w.put_float(l.dist);
            w.put_int(l.focusing);
        }
        flag(w, self.door.is_some());
        if let Some(d) = &self.door {
            // zombie.vehicles.VehicleDoor.save
            flag(w, d.open);
            flag(w, d.locked);
            flag(w, d.lock_broken);
        }
        flag(w, self.window.is_some());
        if let Some(window) = &self.window {
            // zombie.vehicles.VehicleWindow.save
            w.put(self.condition as i8);
            flag(w, window.open);
        }
        w.put_int(self.condition);
        w.put_float(self.wheel_friction);
        w.put_int(self.mechanic_skill_installer);
        w.put_float(self.suspension_compression);
        w.put_float(self.suspension_damping);
        flag(w, self.components.is_some());
        if let Some(components) = &self.components {
            // zombie.entity.GameEntity.saveEntity: a count, then one ByteBlock (its length, the id, the bytes) each
            w.put(components.len() as i8);
            for (id, bytes) in components {
                w.put_int(bytes.len() as i32 + 2);
                w.put_short(*id);
                w.put_bytes(bytes);
            }
        }
        Ok(())
    }
}

impl BaseVehicle {
    /// zombie.vehicles.BaseVehicle.save (with IsoMovingObject.save first): the position is already the one clamped into
    /// its square (`VehicleObject::to_saved`).
    pub fn save(
        &self,
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<Vec<u8>, String> {
        let mut out = ByteBufferWriter::new();
        let w = &mut out;
        // zombie.iso.IsoMovingObject.save
        let m = &self.moving;
        w.put(1);
        w.put(FACTORY_VEHICLE_CLASS_ID);
        for v in [m.offset_x, m.offset_y, m.x, m.y, m.z] {
            w.put_float(v);
        }
        w.put_int(m.dir & 7);
        let table = m.table.as_ref().filter(|t| !t.entries.is_empty());
        flag(w, table.is_some());
        if let Some(t) = table {
            t.save(w);
        }
        w.put_float(self.saved_physics_z);
        for v in self.saved_rot {
            w.put_float(v);
        }
        write_string(w, Some(&self.script_name));
        w.put_int(self.skin_index);
        // getEngine() == null: not running, 0
        let engine = self.parts.engine.and_then(|i| self.parts.parts[i].engine);
        let engine = engine.unwrap_or_default();
        flag(w, engine.running);
        w.put_int(self.front_end_durability);
        w.put_int(self.rear_end_durability);
        w.put_int(self.current_front_end_durability);
        w.put_int(self.current_rear_end_durability);
        w.put_int(engine.loudness);
        w.put_int(engine.quality);
        w.put_int(self.key_id);
        w.put(self.key_spawned);
        flag(w, self.headlights_on);
        flag(w, self.created);
        flag(w, self.sound_horn_on);
        flag(w, self.sound_back_move_on);
        w.put(self.lightbar_lights_mode as i8);
        w.put(self.lightbar_siren_mode as i8);
        w.put_short(self.parts.parts.len() as i16);
        for part in &self.parts.parts {
            part.save(w, factory, not_written)?;
        }
        flag(w, self.key_is_on_door);
        flag(w, self.hotwired);
        flag(w, self.hotwired_broken);
        flag(w, self.keys_in_ignition);
        w.put_float(self.rust);
        w.put_float(self.color_hue);
        w.put_float(self.color_saturation);
        w.put_float(self.color_value);
        w.put_int(engine.power);
        w.put_short(self.vehicle_id);
        w.put_int(self.mechanical_id);
        flag(w, self.alarmed);
        w.put_double(self.vehicle_alarm.start_time);
        write_string(w, self.vehicle_alarm.chosen_sound.as_deref());
        w.put_double(self.siren_start_time);
        save_item(w, self.current_key.as_ref(), factory)?;
        w.put(self.blood_intensity.len() as i8);
        let blood: Vec<_> = self.blood_intensity.iter().collect();
        let ids: Vec<&str> = blood.iter().map(|(id, _)| id.as_str()).collect();
        for i in hash_map_order(&ids) {
            write_string(w, Some(blood[i].0));
            w.put(*blood[i].1);
        }
        flag(w, self.vehicle_towing_id != -1);
        if self.vehicle_towing_id != -1 {
            w.put_int(self.vehicle_towing_id);
            write_string(w, self.tow_attachment_self.as_deref());
            write_string(w, self.tow_attachment_other.as_deref());
            w.put_float(self.row_constraint_z_offset);
        }
        w.put_int(self.vehicle_towed_by_id);
        w.put_float(self.regulator_speed);
        flag(w, self.previously_entered);
        flag(w, self.previously_moved);
        flag(w, self.attempted_key_drop);
        // the length of the animals' part: the byte that says whether there are any, then theirs
        match &self.animals {
            None => {
                w.put_int(1);
                w.put(0);
            }
            Some((crate::zombie::iso::chunk_save::WORLD_VERSION, raw)) => {
                w.put_int(1 + raw.len() as i32);
                w.put(1);
                w.put_bytes(raw);
            }
            Some((version, _)) => {
                return Err(format!(
                    "the trailer's animals are still of version {version}"
                ));
            }
        }
        Ok(out.bytes().to_vec())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use crate::zombie::inventory::inventory_item::{ItemFactory, ItemTemplate};
    use crate::zombie::vehicles::base_vehicle::BaseVehicle;
    use crate::zombie::vehicles::spawned_vehicle::SpawnedVehicle;
    use crate::zombie::vehicles::vehicle_part::{VehicleDoor, VehiclePart, VehicleWindow};
    use crate::zombie::vehicles::vehicles_db2::{SqlStore, VehicleBuffer};

    struct NoItems;
    impl ItemFactory for NoItems {
        fn create_item(&self, _: i16) -> Option<ItemTemplate> {
            None
        }
        fn is_obsolete(&self, _: &str) -> bool {
            false
        }
        fn media_data_from_index(&self, _: i16) -> Option<String> {
            None
        }
    }

    fn vehicle() -> BaseVehicle {
        let mut rand = crate::zombie::core::random::rand_abstract::RandAbstract::new(
            crate::java::Random::new(7),
        );
        let mut v = SpawnedVehicle::new(&mut rand).vehicle;
        (v.moving.x, v.moving.y) = (8003.25, 11210.5);
        v.saved_physics_z = 0.5;
        v.vehicle_towed_by_id = 12;
        v.attempted_key_drop = true;
        v.vehicle_id = 255;
        v.do_damage_overlay = true;
        v.blood_intensity.insert("Front".into(), 9);
        v.parts.add(VehiclePart {
            part_id: "DoorFrontLeft".into(),
            created: true,
            last_updated: 3.5,
            item: None,
            container: None,
            mod_data: None,
            device_data: None,
            light: None,
            door: Some(VehicleDoor {
                open: true,
                locked: false,
                lock_broken: true,
            }),
            engine: None,
            window: Some(VehicleWindow {
                open: true,
                open_delta: 1.0,
            }),
            condition: 73,
            wheel_friction: 0.0,
            mechanic_skill_installer: 4,
            suspension_compression: 0.0,
            suspension_damping: 0.0,
            components: None,
        });
        v
    }

    /// What `load` (proven against the original's own saves by the oracle `vehicles`) reads back is what was saved, from
    /// a row that was written, replaced and at last removed.
    #[test]
    fn a_row_gives_the_vehicle_back() {
        let dir = std::env::temp_dir().join(format!("pz-vehicles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = SqlStore::create(&dir, &mut Vec::new()).expect("store");
        let mut v = vehicle();
        let row = |v: &BaseVehicle| VehicleBuffer::of(5, v, false, &NoItems, &mut Vec::new());
        store.update_vehicle(&row(&v).expect("saved")).expect("row");
        v.moving.x += 8.0;
        store.update_vehicle(&row(&v).expect("saved")).expect("row");
        assert!(store.load_chunk(1000, 1401).expect("rows").is_empty());
        let rows = store.load_chunk(1001, 1401).expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].load_vehicle(&NoItems).expect("vehicle"), v);
        store.remove_vehicle(5).expect("removed");
        assert!(store.load_chunk(1001, 1401).expect("rows").is_empty());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
