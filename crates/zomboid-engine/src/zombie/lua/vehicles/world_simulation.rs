//! zombie.core.physics.WorldSimulation: the calls the vehicles queued go to the physics library, the time passes in
//! steps of 0.01 s, and every vehicle takes its new transform. The library runs in the bridge process
//! (`native::bullet_bridge`), which the ragdolls share (`core::physics::ragdoll_builder`). NOT PORTED: the thrown items.
use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

use super::vehicle::WheelInfo;
use super::{BulletCall, Cx};
use crate::native::bullet_bridge::BulletBridge;
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::physics::physics_meshes::PhysicsMeshes;
use crate::zombie::core::physics::ragdoll_builder::RagdollPhysics;
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;

pub struct WorldSimulation {
    bridge: Rc<RefCell<BulletBridge>>,
    /// The ragdolls, once RagdollBuilder has its skeleton
    pub ragdolls: Option<Rc<RagdollPhysics>>,
    local_time: f32,
    /// `periodSec`
    pub period_sec: f32,
    /// The library's id of each towing constraint the port made
    constraints: HashMap<i32, i32>,
}

/// zombie.scripting.objects.VehicleScript.toBullet: the 200 numbers of a script
pub fn vehicle_script_params(s: &VehicleScript) -> Vec<f32> {
    let mut p = vec![
        s.get_model_scale(),
        s.mass,
        s.roll_influence,
        s.suspension_stiffness,
        s.suspension_compression,
        s.suspension_damping,
        s.max_suspension_travel_cm,
        s.suspension_rest_length,
        // SystemDisabler.getdoHighFriction is off
        s.wheel_friction,
        s.stopping_movement_force,
        s.wheels.len() as f32,
    ];
    let at = s
        .models
        .first()
        .map_or(Vector3f::new(0.0, 0.0, 0.0), |m| m.offset);
    for w in &s.wheels {
        p.push(f32::from(u8::from(w.front)));
        p.push(w.offset.x + at.x);
        p.push(w.offset.y + at.y + s.suspension_rest_length);
        p.push(w.offset.z + at.z);
        p.push(w.radius);
    }
    let c = s.physics_chassis_shape;
    let has_shape = c.x * c.x + c.y * c.y + c.z * c.z > 0.0;
    let chassis = (has_shape && s.use_chassis_physics_collision).then_some(c);
    let count = usize::from(chassis.is_some()) + s.physics_shapes.len();
    p.push(count.max(1) as f32);
    let com = s.center_of_mass_offset;
    if let Some(e) = chassis.or(s.physics_shapes.is_empty().then_some(s.extents)) {
        p.extend([1.0, com.x, com.y, com.z, e.x, e.y, e.z, 0.0, 0.0, 0.0]);
    }
    for shape in &s.physics_shapes {
        let o = shape.offset;
        p.extend([shape.r#type as f32, o.x, o.y, o.z]);
        match shape.r#type {
            1 => {
                let (e, r) = (shape.extents, shape.rotate);
                p.extend([e.x, e.y, e.z, r.x, r.y, r.z]);
            }
            2 => p.push(shape.radius),
            _ => {}
        }
    }
    p.resize(200, 0.0);
    p
}

/// zombie.core.physics.WorldSimulation.compareTransform
fn moved(a: &Transform, b: &Transform) -> bool {
    if (a.origin.x - b.origin.x).abs() > 0.01
        || (a.origin.z - b.origin.z).abs() > 0.01
        || a.origin.y as i32 != b.origin.y as i32
    {
        return true;
    }
    let (f, g) = (a.basis.get_column(2), b.basis.get_column(2));
    (f.x - g.x).abs() > 0.001 || (f.z - g.z).abs() > 0.001
}

impl WorldSimulation {
    /// zombie.core.physics.WorldSimulation.create after `Bullet.init` and the scripts' `toBullet`: `bounds` are the
    /// meta grid's cells (minX, minY, maxX, maxY); `chunks` the chunk map (x, y, width).
    pub fn create(
        cx: &Cx,
        mut bridge: BulletBridge,
        scripts: &[VehicleScript],
        meshes: &PhysicsMeshes,
        bounds: [i32; 4],
        chunks: [i32; 3],
    ) -> io::Result<Self> {
        for s in scripts {
            bridge.define_vehicle_script(&s.get_full_name(), &vehicle_script_params(s))?;
        }
        let offset = [bounds[0] * 256, bounds[1] * 256];
        bridge.init_world(bounds, offset)?;
        // Bullet.initPhysicsMeshes
        bridge.clear_physics_meshes()?;
        for (id, compound, points) in &meshes.shapes {
            bridge.define_physics_mesh(*id, *compound, points)?;
        }
        for (script, shape, points) in &meshes.vehicles {
            bridge.define_vehicle_physics_mesh(script, *shape, points)?;
        }
        bridge.activate_chunk_map(0, chunks[0], chunks[1], chunks[2])?;
        let w = cx.world();
        w.offset.set([offset[0] as f32, offset[1] as f32]);
        w.chunk_grid_width.set(chunks[2]);
        w.created.set(true);
        Ok(WorldSimulation {
            bridge: Rc::new(RefCell::new(bridge)),
            ragdolls: None,
            local_time: 0.0,
            period_sec: 0.0,
            constraints: HashMap::new(),
        })
    }
    pub fn bridge(&self) -> RefMut<'_, BulletBridge> {
        self.bridge.borrow_mut()
    }
    pub fn shared_bridge(&self) -> Rc<RefCell<BulletBridge>> {
        self.bridge.clone()
    }

    fn call(&mut self, c: BulletCall) -> io::Result<()> {
        let b = &mut *self.bridge.borrow_mut();
        match c {
            BulletCall::AddVehicle {
                id,
                at,
                rotation,
                script,
            } => b.add_vehicle(id.into(), at, rotation, &script),
            BulletCall::RemoveVehicle(id) => b.remove_vehicle(id.into()),
            BulletCall::SetActive(id, on) => b.set_vehicle_active(id.into(), on),
            BulletCall::SetStatic(id, on) => b.set_vehicle_static(id.into(), on),
            BulletCall::Teleport { id, at, rotation } => {
                b.teleport_vehicle(id.into(), at, rotation)
            }
            BulletCall::SetTireInflation(id, wheel, v) => b.set_tire_inflation(id.into(), wheel, v),
            BulletCall::SetTireRemoved(id, wheel, v) => b.set_tire_removed(id.into(), wheel, v),
            BulletCall::SetParams(id, p) => b.set_vehicle_params(id.into(), &p),
            BulletCall::SetMass(id, m) => b.set_vehicle_mass(id.into(), m),
            BulletCall::Control {
                id,
                engine,
                brake,
                steering,
            } => b.control_vehicle(id.into(), engine, brake, steering),
            BulletCall::SetVelocityMultiplier(id, max, by) => {
                b.set_vehicle_velocity_multiplier(id.into(), max, by)
            }
            BulletCall::CentralForce(id, f) => b.apply_central_force(id.into(), f),
            BulletCall::Torque(id, t) => b.apply_torque(id.into(), t),
            BulletCall::AddConstraint {
                handle,
                a,
                b: other,
                points,
                rope,
            } => {
                let id = if rope {
                    let mut p = [1.5f32; 7];
                    p[..6].copy_from_slice(&points);
                    b.add_rope_constraint(a.into(), other.into(), p)?
                } else {
                    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
                    let mut p = [0.0f32; 18];
                    p[..6].copy_from_slice(&points);
                    let limits = [FRAC_PI_4, FRAC_PI_2, 0.052_359_88];
                    for (i, l) in limits.into_iter().enumerate() {
                        p[12 + i] = -l;
                        p[15 + i] = l;
                    }
                    b.add_6dof_constraint(a.into(), other.into(), p)?
                };
                self.constraints.insert(handle, id);
                Ok(())
            }
            BulletCall::SetConstraintErp(handle, erp) => {
                if let Some(id) = self.constraints.get(&handle) {
                    for axis in 0..6 {
                        b.set_constraint_erp(*id, erp, axis)?;
                    }
                }
                Ok(())
            }
            BulletCall::RemoveConstraint(handle) => match self.constraints.remove(&handle) {
                Some(id) => b.remove_constraint(id),
                None => Ok(()),
            },
        }
    }
    fn flush(&mut self, cx: &Cx) -> io::Result<()> {
        let calls = std::mem::take(&mut *cx.world().bullet.borrow_mut());
        calls.into_iter().try_for_each(|c| self.call(c))
    }

    /// zombie.core.physics.WorldSimulation.update; `seconds`: GameTime.getPhysicsSecondsSinceLastUpdate
    pub fn update(&mut self, cx: &Cx, seconds: f32) -> io::Result<()> {
        self.flush(cx)?;
        self.local_time += seconds;
        if self.local_time >= 0.01 {
            let steps = (self.local_time / 0.01) as i32;
            self.local_time -= steps as f32 * 0.01;
            let all = cx.world().vehicles.borrow().clone();
            for _ in 0..steps {
                for v in &all {
                    v.apply_squished_impulses(cx);
                    v.apply_accumulated_impulses(cx);
                    v.check_surrounding_chunks(cx);
                }
                self.flush(cx)?;
                self.bridge().step()?;
            }
            self.period_sec = steps as f32 * 0.01;
            if let Some(r) = &self.ragdolls {
                r.bullet_frame_no.set(r.bullet_frame_no.get() + 1);
            }
        }
        let (vehicles, impulses) = self.bridge().read()?;
        for p in vehicles {
            let Some(v) = cx.world().by_id(p.id as i16) else {
                continue;
            };
            let mut t = Transform {
                origin: Vector3f::new(p.origin[0], p.origin[1], p.origin[2]),
                ..Transform::default()
            };
            t.set_rotation(&Quaternionf::from_array(p.rotation));
            v.jni_speed.set(p.speed);
            if v.poly.get().is_some_and(|q| moved(&t, &q.t)) {
                v.poly.set(None);
            }
            v.jni_transform.set(t);
            let [x, y, z] = p.velocity;
            v.jni_linear_velocity.set(Vector3f::new(x, y, z));
            v.jni_is_collide.set(p.is_collide > 0.5);
            let mut wheels = v.wheel_info.get();
            for (to, w) in wheels.iter_mut().zip(&p.wheels) {
                *to = WheelInfo {
                    steering: w[0],
                    rotation: w[1],
                    skid_info: w[2],
                    suspension_length: w[3],
                };
            }
            v.wheel_info.set(wheels);
        }
        for i in impulses {
            let ids = (i.vehicle_a as i16, i.vehicle_b as i16);
            let handle = self.constraints.iter().find(|(_, id)| **id == i.id);
            if let Some(handle) = handle.map(|(h, _)| *h) {
                on_vehicle_constraint_impulse(cx, handle, ids, i.impulse);
            }
        }
        Ok(())
    }
}

/// zombie.core.physics.Bullet.onVehicleConstraintImpulse: a towing that pulls too hard breaks
fn on_vehicle_constraint_impulse(cx: &Cx, handle: i32, (a, b): (i16, i16), impulse: f32) {
    let w = cx.world();
    let (Some(a), Some(b)) = (w.by_id(a), w.by_id(b)) else {
        return;
    };
    let upright = a.get_up_vector_dot() > 0.8 && b.get_up_vector_dot() > 0.8;
    if impulse < if upright { 1500.0 } else { 500.0 } {
        return;
    }
    let recently = a.constraint_changed_time.get() + 2000 > w.now_ms.get();
    if a.constraint_towing.get() == handle && !recently {
        a.break_constraint(cx, true);
        a.play_sound(cx, "BreakMetalItem");
    }
}
