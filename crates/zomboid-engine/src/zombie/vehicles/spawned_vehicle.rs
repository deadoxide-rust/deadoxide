//! A zombie.vehicles.BaseVehicle between its constructor and `createPhysics`: what a new chunk's spawning
//! (`iso_chunk_add_vehicles`) decides about it.
use super::base_vehicle::{BaseVehicle, VehicleAlarm, VehicleParts};
use super::quadrangles_intersection::is_quadrangles_are_intersected;
use crate::java::JavaRandom;
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_moving_object::IsoMovingObject;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;

#[derive(Clone, Debug, PartialEq)]
pub struct SpawnedVehicle {
    /// The fields a save keeps; no parts yet
    pub vehicle: BaseVehicle,
    /// `respawnZone`
    pub zone: String,
    /// `type`: the VehicleType's name
    pub vehicle_type: Option<String>,
    pub do_color: bool,
    pub jni_transform: Transform,
    has_script: bool,
}

/// zombie.vehicles.BaseVehicle.getWorldPos: `t` is `jniTransform`, `offset` the WorldSimulation's.
pub fn get_world_pos(t: &Transform, local: Vector3f, offset: [f32; 2]) -> Vector3f {
    let turned = Transform {
        basis: t.basis,
        origin: Vector3f::default(),
    }
    .transform(&local);
    let phys_x = t.origin.x + offset[0];
    let phys_y = t.origin.z + offset[1];
    let phys_z = t.origin.y / 2.44949;
    Vector3f::new(phys_x + turned.x, phys_y + turned.z, phys_z + turned.y)
}

/// zombie.vehicles.BaseVehicle.testCollisionWithVehicle's corners of one vehicle.
pub fn corners(t: &Transform, script: &VehicleScript, offset: [f32; 2]) -> [Vector2; 4] {
    let (e, c) = (&script.extents, &script.center_of_mass_offset);
    let at = |x: f32, z: f32| {
        let p = get_world_pos(t, Vector3f::new(x, 0.0, z), offset);
        Vector2::new(p.x, p.y)
    };
    [
        at(c.x + e.x * 0.5, c.z + e.z * 0.5),
        at(c.x - e.x * 0.5, c.z + e.z * 0.5),
        at(c.x - e.x * 0.5, c.z - e.z * 0.5),
        at(c.x + e.x * 0.5, c.z - e.z * 0.5),
    ]
}

/// zombie.vehicles.BaseVehicle.doVehicleColor: hue, saturation, value (the hue stays when the car has no colour).
pub fn do_vehicle_color<J: JavaRandom>(
    do_color: bool,
    script: Option<&VehicleScript>,
    hue: f32,
    rand: &mut RandAbstract<J>,
) -> [f32; 3] {
    if !do_color {
        return [hue, 0.1, 0.9];
    }
    // colorHue and colorValue are drawn first, then overwritten
    rand.next_float(0.0, 0.0);
    rand.next_float(0.3, 0.6);
    let (mut hue, mut saturation, mut value);
    let rng = rand.next(100);
    if rng < 20 {
        hue = rand.next_float(0.0, 0.03);
        saturation = rand.next_float(0.85, 1.0);
        value = rand.next_float(0.55, 0.85);
    } else if rng < 32 {
        hue = rand.next_float(0.55, 0.61);
        saturation = rand.next_float(0.85, 1.0);
        value = rand.next_float(0.65, 0.75);
    } else if rng < 67 {
        hue = 0.15;
        saturation = rand.next_float(0.0, 0.1);
        value = rand.next_float(0.7, 0.8);
    } else if rng < 89 {
        hue = rand.next_float(0.0, 1.0);
        saturation = rand.next_float(0.0, 0.1);
        value = rand.next_float(0.1, 0.25);
    } else {
        hue = rand.next_float(0.0, 1.0);
        saturation = rand.next_float(0.6, 0.75);
        value = rand.next_float(0.3, 0.7);
    }
    if let Some(s) = script {
        if s.forced_hue > -1.0 {
            hue = s.forced_hue;
        }
        if s.forced_sat > -1.0 {
            saturation = s.forced_sat;
        }
        if s.forced_val > -1.0 {
            value = s.forced_val;
        }
    }
    [hue, saturation, value]
}

/// zombie.vehicles.VehicleAlarm.chooseSound
pub fn choose_alarm_sound<J: JavaRandom>(
    chosen: &mut Option<String>,
    script: Option<&VehicleScript>,
    rand: &mut RandAbstract<J>,
) {
    let Some(sounds) = script.map(|s| &s.sound).filter(|s| s.alarm_enable) else {
        *chosen = None;
        return;
    };
    let choices: Vec<&String> = sounds.alarm.iter().chain(&sounds.alarm_loop).collect();
    if !chosen.as_ref().is_some_and(|c| choices.contains(&c)) {
        *chosen = if choices.is_empty() {
            None
        } else {
            Some(choices[rand.next(choices.len() as i32) as usize].clone())
        };
    }
}

impl SpawnedVehicle {
    /// zombie.vehicles.BaseVehicle.<init>(IsoCell): the key id, then the rust.
    pub fn new<J: JavaRandom>(rand: &mut RandAbstract<J>) -> Self {
        let key_id = rand.next(100_000_000);
        let rust = rand.next_range(0, 2) as f32;
        SpawnedVehicle {
            vehicle: BaseVehicle {
                moving: IsoMovingObject::at(0.0, 0.0, 0.0),
                saved_physics_z: f32::NAN,
                saved_rot: [0.0, 0.0, 0.0, 1.0],
                script_name: "Base.PickUpTruck".into(),
                skin_index: -1,
                front_end_durability: 100,
                rear_end_durability: 100,
                current_front_end_durability: 100,
                current_rear_end_durability: 100,
                key_id,
                key_spawned: 0,
                headlights_on: false,
                created: false,
                sound_horn_on: false,
                sound_back_move_on: false,
                lightbar_lights_mode: 0,
                lightbar_siren_mode: 0,
                parts: VehicleParts::default(),
                key_is_on_door: false,
                hotwired: false,
                hotwired_broken: false,
                keys_in_ignition: false,
                rust,
                color_hue: 0.0,
                color_saturation: 0.0,
                color_value: 0.0,
                mechanical_id: 0,
                alarmed: false,
                vehicle_alarm: VehicleAlarm::default(),
                siren_start_time: 0.0,
                current_key: None,
                blood_intensity: Default::default(),
                vehicle_towing_id: -1,
                tow_attachment_self: None,
                tow_attachment_other: None,
                row_constraint_z_offset: 0.0,
                regulator_speed: 0.0,
                previously_entered: false,
                previously_moved: false,
                do_damage_overlay: false,
                vehicle_id: -1,
                vehicle_towed_by_id: -1,
                attempted_key_drop: false,
                animals: None,
            },
            zone: String::new(),
            vehicle_type: None,
            do_color: true,
            jni_transform: Transform::default(),
            has_script: false,
        }
    }

    /// zombie.vehicles.BaseVehicle.setScript(String) of a vehicle that no save loaded, for a script that exists.
    pub fn set_script<J: JavaRandom>(
        &mut self,
        script: &VehicleScript,
        rand: &mut RandAbstract<J>,
    ) {
        let v = &mut self.vehicle;
        v.script_name = script.get_full_name();
        if !self.has_script {
            v.front_end_durability = 99999;
            v.rear_end_durability = 99999;
        }
        self.has_script = true;
        v.front_end_durability = v.front_end_durability.min(script.front_end_health);
        v.rear_end_durability = v.rear_end_durability.min(script.rear_end_health);
        v.current_front_end_durability = v.front_end_durability;
        v.current_rear_end_durability = v.rear_end_durability;
        [v.color_hue, v.color_saturation, v.color_value] =
            do_vehicle_color(self.do_color, Some(script), v.color_hue, rand);
        choose_alarm_sound(&mut v.vehicle_alarm.chosen_sound, Some(script), rand);
    }

    /// zombie.vehicles.BaseVehicle.setSkinIndex
    pub fn set_skin_index(&mut self, index: i32, skin_count: i32) {
        if index >= 0 && index <= skin_count {
            self.vehicle.skin_index = index;
        }
    }

    pub fn dir(&self) -> IsoDirections {
        IsoDirections::from_index(self.vehicle.moving.dir)
    }
    pub fn set_dir(&mut self, dir: IsoDirections) {
        self.vehicle.moving.dir = dir.ordinal() as i32;
    }

    /// `savedRot.setAngleAxis(angle, 0, 1, 0)`, then `jniTransform.setRotation(savedRot)`.
    pub fn set_angle(&mut self, angle: f32) {
        let mut q = Quaternionf::default();
        q.set_angle_axis(angle, 0.0, 1.0, 0.0);
        self.vehicle.saved_rot = q.to_array();
        self.jni_transform.set_rotation(&q);
    }

    /// `setX`, `setY`, `setZ`, then `jniTransform.origin.set(x - offsetX, z, y - offsetY)`.
    pub fn set_position(&mut self, [x, y, z]: [f32; 3], offset: [f32; 2]) {
        let m = &mut self.vehicle.moving;
        (m.x, m.y, m.z) = (x, y, z);
        self.jni_transform.origin = Vector3f::new(x - offset[0], z, y - offset[1]);
    }

    /// zombie.vehicles.BaseVehicle.testCollisionWithVehicle
    pub fn test_collision_with_vehicle(
        &self,
        script: &VehicleScript,
        other: &SpawnedVehicle,
        other_script: &VehicleScript,
        offset: [f32; 2],
    ) -> bool {
        is_quadrangles_are_intersected(
            &corners(&self.jni_transform, script, offset),
            &corners(&other.jni_transform, other_script, offset),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java;

    fn car(x: f32, angle: f32) -> SpawnedVehicle {
        let mut v = SpawnedVehicle::new(&mut RandAbstract::new(java::Random::new(1)));
        v.set_angle(angle);
        v.set_position([x, 100.0, 0.0], [0.0, 0.0]);
        v
    }

    /// Two cars 2 wide and 5 long, 3 squares apart side by side, do not touch until one is turned across.
    #[test]
    fn cars_side_by_side_touch_when_one_turns() {
        let mut s = VehicleScript::new("Base");
        s.extents = Vector3f::new(2.0, 1.0, 5.0);
        s.center_of_mass_offset = Vector3f::default();
        let a = car(100.0, 0.0);
        assert!(!a.test_collision_with_vehicle(&s, &car(103.0, 0.0), &s, [0.0, 0.0]));
        let turned = car(103.0, std::f32::consts::FRAC_PI_2);
        assert!(a.test_collision_with_vehicle(&s, &turned, &s, [0.0, 0.0]));
    }
}
