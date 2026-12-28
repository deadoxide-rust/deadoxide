//! Saved vehicle obstruction geometry: BaseVehicle, VehiclePoly and PolyPolyIntersect.
use super::base_vehicle::BaseVehicle;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;

pub type Quad = [[f32; 2]; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedVehiclePolygons {
    pub body: Quad,
    pub shadow: Quad,
    pub level: i32,
}

// JOML Matrix3f.rotation(Quaternionfc), column-major, including non-unit
// quaternion scaling. Do not normalize the saved quaternion here.
fn basis([x, y, z, w]: [f32; 4]) -> [[f32; 3]; 3] {
    let (ww, xx, yy, zz) = (w * w, x * x, y * y, z * z);
    let (zw, xy, xz, yw, yz, xw) = (z * w, x * y, x * z, y * w, y * z, x * w);
    let (zw, xy, xz, yw, yz, xw) = (zw + zw, xy + xy, xz + xz, yw + yw, yz + yz, xw + xw);
    [
        [ww + xx - zz - yy, xy + zw, xz - yw],
        [-zw + xy, yy - zz + ww - xx, yz + xw],
        [yw + xz, yz - xw, zz - yy - xx + ww],
    ]
}

// Transform.getRotation -> JOML getUnnormalizedRotation. Only x is
// needed, but its sign must come from the recovered rotation, not savedRot.
fn recovered_x(mut m: [[f32; 3]; 3]) -> f32 {
    for col in &mut m {
        let inv = 1.0 / (col[0] * col[0] + col[1] * col[1] + col[2] * col[2]).sqrt();
        for a in col {
            *a *= inv;
        }
    }
    let a = m[0][0];
    let b = m[1][1];
    let c = m[2][2];
    let trace = a + b + c;
    if trace >= 0.0 {
        (m[1][2] - m[2][1]) * (0.5 / (trace + 1.0).sqrt())
    } else if a >= b && a >= c {
        (a - (b + c) + 1.0).sqrt() * 0.5
    } else if b > c {
        (m[1][0] + m[0][1]) * (0.5 / (b - (c + a) + 1.0).sqrt())
    } else {
        (m[0][2] + m[2][0]) * (0.5 / (c - (a + b) + 1.0).sqrt())
    }
}

/// PolyPolyIntersect.intersects: float products and addition, widened
/// to double afterwards. Touching intervals count as intersecting.
pub fn polygons_intersect(a: &Quad, b: &Quad) -> bool {
    for poly in [a, b] {
        for i in 0..4 {
            let p = poly[i];
            let q = poly[(i + 1) % 4];
            let n = [q[1] - p[1], p[0] - q[0]];
            let project = |poly: &Quad| {
                let mut min = f64::MAX;
                let mut max = f64::NEG_INFINITY;
                for p in poly {
                    let value = f64::from(n[0] * p[0] + n[1] * p[1]);
                    if value < min {
                        min = value;
                    }
                    if value > max {
                        max = value;
                    }
                }
                (min, max)
            };
            let (amin, amax) = project(a);
            let (bmin, bmax) = project(b);
            if amax < bmin || bmax < amin {
                return false;
            }
        }
    }
    true
}

fn square(x: i32, y: i32) -> Quad {
    let x = x as f32;
    let y = y as f32;
    [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]]
}

impl SavedVehiclePolygons {
    /// Caller supplies the original WorldSimulation offset and determines
    /// resident/current/controller eligibility; a saved object alone cannot
    /// establish those runtime conditions.
    pub fn from_saved(
        vehicle: &BaseVehicle,
        script: &VehicleScript,
        offset: [f32; 2],
    ) -> Option<Self> {
        if vehicle.script_name != script.get_full_name() {
            return None;
        }
        Self::from_pose(
            [vehicle.moving.x, vehicle.moving.y, vehicle.moving.z],
            vehicle.saved_rot,
            script,
            offset,
        )
    }

    pub fn from_pose(
        position: [f32; 3],
        rotation: [f32; 4],
        script: &VehicleScript,
        offset: [f32; 2],
    ) -> Option<Self> {
        let ext = &script.extents;
        let com = &script.center_of_mass_offset;
        let se = &script.shadow_extents;
        let so = &script.shadow_offset;
        if !position
            .into_iter()
            .chain(rotation)
            .chain(offset)
            .chain([ext.x, ext.y, ext.z, com.x, com.z, se.x, se.y, so.x, so.y])
            .all(f32::is_finite)
            || rotation.iter().all(|v| *v == 0.0)
        {
            return None;
        }
        let m = basis(rotation);
        let qx = recovered_x(m);
        if !qx.is_finite() {
            return None;
        }
        // BaseVehicle.load followed by getWorldPos: preserve subtract/add
        // of the physics offset. The local basis transform has zero origin.
        let px = (position[0] - offset[0]) + offset[0];
        let py = (position[1] - offset[1]) + offset[1];
        let point = |x: f32, y: f32, z: f32| {
            // JOML default joml.useMathFma=false: nested multiply-add order.
            let row = |i: usize| m[0][i] * x + (m[1][i] * y + m[2][i] * z);
            [px + (row(0) + 0.0), py + (row(2) + 0.0)]
        };
        let (w, h, l) = (ext.x / 2.0, ext.y / 2.0, ext.z / 2.0);
        let (left, right) = if qx < 0.0 { (0.0, h) } else { (h, 0.0) };
        let mut body = [
            point(com.x - w, left, com.z + l),
            point(com.x + w, right, com.z + l),
            point(com.x + w, right, com.z - l),
            point(com.x - w, left, com.z - l),
        ];
        // VehiclePoly uses an int accumulator, narrowing after each edge.
        let mut sum = 0i32;
        for i in 0..4 {
            let a = body[i];
            let b = body[(i + 1) % 4];
            sum = (sum as f32 + (b[0] - a[0]) * (b[1] + a[1])) as i32;
        }
        if sum < 0 {
            body.swap(1, 3);
        }
        let (w, l) = (se.x / 2.0, se.y / 2.0);
        let shadow = [
            point(so.x - w, 0.0, so.y + l),
            point(so.x + w, 0.0, so.y + l),
            point(so.x + w, 0.0, so.y - l),
            point(so.x - w, 0.0, so.y - l),
        ];
        if !body
            .iter()
            .chain(shadow.iter())
            .flatten()
            .all(|v| v.is_finite())
        {
            return None;
        }
        Some(Self {
            body,
            shadow,
            level: fastfloor(position[2]),
        })
    }

    pub fn intersects_square(&self, x: i32, y: i32, z: i32) -> bool {
        z == self.level && polygons_intersect(&square(x, y), &self.body)
    }
    pub fn intersects_square_with_shadow(&self, x: i32, y: i32, z: i32) -> bool {
        z == self.level && polygons_intersect(&square(x, y), &self.shadow)
    }
    /// Ordinary door: original shadow query on the door sweep square.
    pub fn ordinary_door_obstructed(&self, x: i32, y: i32, z: i32) -> bool {
        self.intersects_square_with_shadow(x, y, z)
    }
    /// Double-door: original body query over the half-open sweep rectangle.
    pub fn double_door_obstructed(
        &self,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        z: i32,
    ) -> bool {
        (min_y..max_y).any(|y| (min_x..max_x).any(|x| self.intersects_square(x, y, z)))
    }
    /// Garage: body must intersect both the owner and opposite square.
    pub fn garage_door_obstructed(&self, x: i32, y: i32, z: i32, north: bool) -> bool {
        self.intersects_square(x, y, z)
            && self.intersects_square(
                x - if north { 0 } else { 1 },
                y - if north { 1 } else { 0 },
                z,
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sat_touching_and_separated() {
        let a = square(0, 0);
        assert!(polygons_intersect(&a, &square(1, 0)));
        assert!(!polygons_intersect(&a, &square(2, 0)));
    }
    #[test]
    fn saved_pose_body_shadow_and_level() {
        let mut script = VehicleScript::new("Base");
        script.extents.x = 2.0;
        script.extents.y = 2.0;
        script.extents.z = 4.0;
        script.shadow_extents.x = 4.0;
        script.shadow_extents.y = 6.0;
        let poly = SavedVehiclePolygons::from_pose(
            [10.0, 20.0, 1.25],
            [0.0, 0.0, 0.0, 1.0],
            &script,
            [256.0, 256.0],
        )
        .unwrap();
        assert_eq!(
            poly.body,
            [[9.0, 22.0], [11.0, 22.0], [11.0, 18.0], [9.0, 18.0]]
        );
        assert_eq!(
            poly.shadow,
            [[8.0, 23.0], [12.0, 23.0], [12.0, 17.0], [8.0, 17.0]]
        );
        assert!(poly.intersects_square(10, 20, 1));
        assert!(!poly.intersects_square(10, 20, 0));
        assert!(!poly.intersects_square(12, 20, 1));
        assert!(poly.ordinary_door_obstructed(12, 20, 1));
        assert!(poly.garage_door_obstructed(10, 20, 1, false));
        assert!(!poly.garage_door_obstructed(8, 20, 1, false));
        assert!(poly.double_door_obstructed(10, 20, 12, 22, 1));
    }
}
