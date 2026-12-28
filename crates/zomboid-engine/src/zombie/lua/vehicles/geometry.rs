//! zombie.vehicles.BaseVehicle: positions, areas, the polygons (zombie.pathfind.VehiclePoly), speed and rest.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // the comparisons as written in Java: a NaN takes the same branch
use std::rc::Rc;

use super::part::VehiclePartObject;
use super::vehicle::{chr_xyz, Chr, VehicleObject};
use super::{BulletCall, Cx};
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::transform::Transform;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::pathfind::collide_with_obstacles::{
    contains_point, edges_cross_line, CollidingVehicle,
};
use crate::zombie::scripting::objects::vehicle_script::{Area, VehicleScript};
use crate::zombie::vehicles::spawned_vehicle::get_world_pos;

/// The four corners of a zombie.pathfind.VehiclePoly (`borders`).
pub type Quad = [Vector2; 4];

/// `poly`, `polyPlusRadius` and `shadowCoord`, made together when `polyDirty`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Polys {
    /// `VehiclePoly.t`
    pub t: Transform,
    pub poly: Quad,
    pub plus_radius: Quad,
    pub shadow: Quad,
    pub z: f32,
}

/// zombie.pathfind.VehiclePoly.init(BaseVehicle, float)
fn vehicle_poly(t: &Transform, script: &VehicleScript, offset: [f32; 2], radius: f32) -> Quad {
    let (ext, com) = (&script.extents, &script.center_of_mass_offset);
    let q = t.get_rotation();
    let width = (ext.x * 1.0 + radius * 2.0) / 2.0;
    let length = (ext.z * 1.0 + radius * 2.0) / 2.0;
    let height = (ext.y * 1.0 + radius * 2.0) / 2.0;
    let at = |x: f32, y: f32, z: f32| {
        let p = get_world_pos(t, Vector3f::new(x, y, z), offset);
        Vector2::new(p.x, p.y)
    };
    let (left, right) = if q.x < 0.0 {
        (0.0, height)
    } else {
        (height, 0.0)
    };
    let mut coords = [
        at(com.x - width, left, com.z + length),
        at(com.x + width, right, com.z + length),
        at(com.x + width, right, com.z - length),
        at(com.x - width, left, com.z - length),
    ];
    let mut sum = 0i32;
    for i in 0..4 {
        let (a, b) = (coords[i], coords[(i + 1) % 4]);
        sum = (sum as f32 + (b.x - a.x) * (b.y + a.y)) as i32;
    }
    if sum < 0 {
        coords.swap(1, 3);
    }
    coords
}

/// What BaseVehicle.getPoly makes when `polyDirty`: `poly`, `polyPlusRadius` and initShadowPoly
pub fn polys_of(
    t: &Transform,
    script: &VehicleScript,
    offset: [f32; 2],
    garage: bool,
    z: f32,
) -> Polys {
    let reduction = if garage { -0.3f32 } else { 0.0 };
    let (se, so) = (script.shadow_extents, script.shadow_offset);
    let (w, l) = (se.x / 2.0, se.y / 2.0);
    let shadow = |x: f32, z: f32| {
        let p = get_world_pos(t, Vector3f::new(x, 0.0, z), offset);
        Vector2::new(p.x, p.y)
    };
    Polys {
        t: *t,
        poly: vehicle_poly(t, script, offset, 0.0),
        plus_radius: vehicle_poly(t, script, offset, 0.15 + reduction),
        shadow: [
            shadow(so.x - w, so.y + l),
            shadow(so.x + w, so.y + l),
            shadow(so.x + w, so.y - l),
            shadow(so.x - w, so.y - l),
        ],
        z,
    }
}

/// zombie.core.math.PZMath.closestPointOnLineSegment(x1, y1, x2, y2, px, py, 0.0, out)
pub fn closest_point_on_line_segment(a: Vector2, b: Vector2, px: f32, py: f32) -> (f64, Vector2) {
    let (dx, dy) = (f64::from(b.x - a.x), f64::from(b.y - a.y));
    let len = dx * dx + dy * dy;
    let from = |p: Vector2| {
        let (x, y) = (f64::from(px - p.x), f64::from(py - p.y));
        (x * x + y * y, p)
    };
    if len < 1.0e-12 {
        return from(a);
    }
    let u = (f64::from(px - a.x) * dx + f64::from(py - a.y) * dy) / len;
    if u <= 0.0 {
        from(a)
    } else if u >= 1.0 {
        from(b)
    } else {
        let (x, y) = (f64::from(a.x) + u * dx, f64::from(a.y) + u * dy);
        let (ex, ey) = (f64::from(px) - x, f64::from(py) - y);
        (ex * ex + ey * ey, Vector2::new(x as f32, y as f32))
    }
}

/// zombie.core.math.PZMath.closestPointsOnLineSegments: the squared distance between the two
fn closest_points_on_line_segments(a: [Vector2; 2], b: [Vector2; 2]) -> f32 {
    let (rx, ry) = (b[0].x - a[0].x, b[0].y - a[0].y);
    let (ux, uy) = (a[1].x - a[0].x, a[1].y - a[0].y);
    let (vx, vy) = (b[1].x - b[0].x, b[1].y - b[0].y);
    let (ru, rv) = (rx * ux + ry * uy, rx * vx + ry * vy);
    let (uu, uv, vv) = (ux * ux + uy * uy, ux * vx + uy * vy, vx * vx + vy * vy);
    let det = uu * vv - uv * uv;
    let (s, t);
    if f64::from(det) < 1.0e-6 * f64::from(uu) * f64::from(vv) {
        s = pz_math::clamp_01(ru / uu);
        t = 0.0;
    } else {
        s = pz_math::clamp_01((ru * vv - rv * uv) / det);
        t = pz_math::clamp_01((ru * uv - rv * uu) / det);
    }
    let new_s = pz_math::clamp_01((t * uv + ru) / uu);
    let new_t = pz_math::clamp_01((s * uv - rv) / vv);
    let p1 = (a[0].x + new_s * ux, a[0].y + new_s * uy);
    let p2 = (b[0].x + new_t * vx, b[0].y + new_t * vy);
    let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
    dx * dx + dy * dy
}

impl VehicleObject {
    pub fn xyz(&self) -> (f32, f32, f32) {
        let m = self.moving.borrow();
        (m.x, m.y, m.z)
    }
    pub fn set_xyz(&self, x: f32, y: f32, z: f32) {
        let mut m = self.moving.borrow_mut();
        (m.x, m.y, m.z) = (x, y, z);
    }
    /// The square under the vehicle (`getSquare`): its coordinates
    pub fn square_at(&self) -> (i32, i32, i32) {
        let (x, y, z) = self.xyz();
        let f = pz_math::fastfloor;
        (f(x), f(y), f(z))
    }

    /// zombie.vehicles.BaseVehicle.getWorldPos
    pub fn get_world_pos(&self, cx: &Cx, local: Vector3f) -> Vector3f {
        get_world_pos(&self.jni_transform.get(), local, cx.world().offset.get())
    }
    /// zombie.vehicles.BaseVehicle.getLocalPos (the height is not read)
    pub fn get_local_pos(&self, cx: &Cx, x: f32, y: f32) -> Vector3f {
        let o = cx.world().offset.get();
        let t = self.jni_transform.get().inverse();
        t.transform(&Vector3f::new(x - o[0], 0.0, y - o[1]))
    }
    /// zombie.vehicles.BaseVehicle.getPassengerPositionWorldPos
    pub fn get_passenger_position_world_pos(
        &self,
        cx: &Cx,
        at: Vector3f,
    ) -> Result<Vector3f, Fail> {
        let script = self.need_script()?;
        let m = script.models.first().ok_or_else(npe)?.offset;
        let local = Vector3f::new(m.x + at.x, m.y + at.y, m.z + at.z);
        let mut out = self.get_world_pos(cx, local);
        out.z = pz_math::fastfloor(self.xyz().2) as f32;
        Ok(out)
    }

    /// The vehicle as a character on foot, a door or a path meets it
    pub fn colliding(&self, cx: &Cx) -> Option<CollidingVehicle> {
        let p = self.polys(cx)?;
        Some(CollidingVehicle {
            chunk: self.chunk.get()?,
            square: self.square_at(),
            z: self.xyz().2,
            poly: p.poly,
            plus_radius: p.plus_radius,
            shadow: p.shadow,
        })
    }

    /// zombie.vehicles.BaseVehicle.getPoly / getPolyPlusRadius
    pub fn polys(&self, cx: &Cx) -> Option<Polys> {
        if let Some(p) = self.poly.get() {
            return Some(p);
        }
        let script = self.script()?;
        let offset = cx.world().offset.get();
        // radiusReductionInGarage: the room under the vehicle is a "garagestorage"
        let (x, y, z) = self.square_at();
        let garage = cx.square(x, y, z).is_some_and(|s| s.garage);
        let p = polys_of(
            &self.jni_transform.get(),
            &script,
            offset,
            garage,
            self.xyz().2,
        );
        self.poly.set(Some(p));
        Some(p)
    }
    pub fn is_in_bounds(&self, cx: &Cx, x: f32, y: f32) -> bool {
        self.polys(cx)
            .is_some_and(|p| contains_point(&p.poly, x, y))
    }
    /// zombie.vehicles.BaseVehicle.getClosestPointOnPoly(float, float, Vector2f)
    pub fn get_closest_point_on_poly(&self, cx: &Cx, x: f32, y: f32) -> (f32, Vector2) {
        let Some(p) = self.polys(cx) else {
            return (0.0, Vector2::new(x, y));
        };
        let mut best = (f64::from(f32::MAX), Vector2::new(x, y));
        for i in 0..4 {
            let c = closest_point_on_line_segment(p.poly[i], p.poly[(i + 1) % 4], x, y);
            if c.0 < best.0 {
                best = c;
            }
        }
        (best.0 as f32, best.1)
    }

    /// zombie.vehicles.BaseVehicle.getClosestPointOnPoly(BaseVehicle, Vector2f, Vector2f): the squared distance
    pub fn distance_sq_to_poly(&self, cx: &Cx, other: &VehicleObject) -> f32 {
        let ((x, y, _), (ox, oy, _)) = (self.xyz(), other.xyz());
        let (a, b) = match (self.polys(cx), other.polys(cx)) {
            (None, None) => return (ox - x) * (ox - x) + (oy - y) * (oy - y),
            (None, Some(_)) => return other.get_closest_point_on_poly(cx, x, y).0,
            (Some(_), None) => return self.get_closest_point_on_poly(cx, ox, oy).0,
            (Some(a), Some(b)) => (a.poly, b.poly),
        };
        let mut best = f32::MAX;
        for i in 0..4 {
            for j in 0..4 {
                let (p, q) = ([a[i], a[(i + 1) % 4]], [b[j], b[(j + 1) % 4]]);
                best = best.min(closest_points_on_line_segments(p, q));
            }
        }
        best
    }
    /// The vehicle part of zombie.pathfind.LineClearCollideMain.isNotClearOld: the end lies in `polyPlusRadius`
    /// (canStandAtOld), or an edge of `poly` crosses one of the line made 0.15 wide on each side.
    pub fn blocks_line(&self, cx: &Cx, from: [f32; 2], to: [f32; 2], z: i32) -> bool {
        let Some(p) = self.polys(cx) else {
            return false;
        };
        if self.added_to_world.get()
            && pz_math::fastfloor(self.xyz().2) == z
            && contains_point(&p.plus_radius, to[0], to[1])
        {
            return true;
        }
        if self.vehicle_id.get() == -1 {
            return false;
        }
        edges_cross_line(&p.poly, from, to)
    }

    // ---- areas ----

    pub fn get_area(&self, id: &str) -> Option<Area> {
        let script = self.script()?;
        let mut areas = script.areas.iter();
        areas.find(|a| a.id.as_deref() == Some(id)).cloned()
    }
    /// zombie.vehicles.BaseVehicle.areaPositionWorld
    pub fn area_position_world(&self, cx: &Cx, area: &Area) -> Vector2 {
        let p = self.get_world_pos(cx, Vector3f::new(area.x, 0.0, area.y));
        Vector2::new(p.x, p.y)
    }
    /// zombie.vehicles.BaseVehicle.areaPositionLocal
    pub fn area_position_local(&self, cx: &Cx, area: &Area) -> Vector2 {
        let c = self.area_position_world(cx, area);
        let v = self.get_local_pos(cx, c.x, c.y);
        Vector2::new(v.x, v.z)
    }
    /// zombie.vehicles.BaseVehicle.areaPositionWorld4PlayerInteract
    pub fn area_position_world_4_player_interact(
        &self,
        cx: &Cx,
        area: &Area,
    ) -> Result<Vector2, Fail> {
        let script = self.need_script()?;
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let p = self.area_position_world(cx, area);
        let mut v = self.get_local_pos(cx, p.x, p.y);
        if !(area.x > com.x + ext.x / 2.0) && !(area.x < com.x - ext.x / 2.0) {
            if area.y > 0.0 {
                v.z -= area.h * 0.3;
            } else {
                v.z += area.h * 0.3;
            }
        } else if area.x > 0.0 {
            v.x -= area.w * 0.3;
        } else {
            v.x += area.w * 0.3;
        }
        let w = self.get_world_pos(cx, v);
        Ok(Vector2::new(w.x, w.y))
    }
    pub fn get_area_center(&self, cx: &Cx, id: &str) -> Option<Vector2> {
        let area = self.get_area(id)?;
        Some(self.area_position_world(cx, &area))
    }
    /// zombie.vehicles.BaseVehicle.isInArea(String, float, float)
    pub fn is_in_area(&self, cx: &Cx, id: Option<&str>, x: f32, y: f32) -> bool {
        let Some(area) = id.and_then(|id| self.get_area(id)) else {
            return false;
        };
        let center = self.area_position_local(cx, &area);
        let p = self.get_local_pos(cx, x, y);
        let (min_x, min_y) = (center.x - area.w / 2.0, center.y - area.h / 2.0);
        let (max_x, max_y) = (center.x + area.w / 2.0, center.y + area.h / 2.0);
        p.x >= min_x && p.x < max_x && p.z >= min_y && p.z < max_y
    }
    /// zombie.vehicles.BaseVehicle.getAreaDist
    pub fn get_area_dist(&self, cx: &Cx, id: Option<&str>, x: f32, y: f32) -> f32 {
        let Some(area) = id.and_then(|id| self.get_area(id)) else {
            return 999.0;
        };
        let p = self.get_local_pos(cx, x, y);
        let min_x = (area.x - area.w / 2.0).abs();
        let min_y = (area.y - area.h / 2.0).abs();
        (p.x + min_x).abs() + (p.z + min_y).abs()
    }

    /// zombie.vehicles.BaseVehicle.getUseablePart(IsoGameCharacter, boolean)
    pub fn get_useable_part(
        &self,
        cx: &mut Cx,
        chr: &Chr,
        check_dir: bool,
    ) -> Result<Option<Rc<VehiclePartObject>>, Fail> {
        let [chr_x, chr_y, chr_z] = chr_xyz(chr)?;
        let (x, y, z) = self.xyz();
        if cx.world().player_vehicle.borrow().is_some()
            || pz_math::fastfloor(z) != pz_math::fastfloor(chr_z)
        {
            return Ok(None);
        }
        let (dx, dy) = (chr_x - x, chr_y - y);
        // IsoMovingObject.DistTo
        if f64::from(dx * dx + dy * dy).sqrt() as f32 > 6.0 {
            return Ok(None);
        }
        let Some(script) = self.script() else {
            return Ok(None);
        };
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let (min_y, max_y) = (com.z - ext.z / 2.0, com.z + ext.z / 2.0);
        for part in self.part_list() {
            let Some(id) = part.get_area() else { continue };
            if !self.is_in_area(cx, Some(&id), chr_x, chr_y)
                || part.get_lua_function("use").is_none_or(|f| f.is_empty())
            {
                continue;
            }
            let Some(area) = self.get_area(&id) else {
                continue;
            };
            let center = self.area_position_local(cx, &area);
            let mut test = Vector3f::default();
            if !(center.y >= max_y) && !(center.y <= min_y) {
                test.z = center.y;
            } else {
                test.x = center.x;
            }
            if !check_dir {
                return Ok(Some(part));
            }
            let to = self.get_world_pos(cx, test);
            let mut v = Vector2::new(to.x - chr_x, to.y - chr_y);
            v.normalize();
            let f = cx.forward_direction(chr)?;
            let dot = v.x * f.x + v.y * f.y;
            let from = [chr_x, chr_y];
            let z = pz_math::fastfloor(chr_z);
            if dot > 0.5 && !cx.line_clear_collide(from, [to.x, to.y], z, self, false, true)? {
                return Ok(Some(part));
            }
            break;
        }
        Ok(None)
    }

    /// zombie.vehicles.BaseVehicle.getClosestWindow
    pub fn get_closest_window(
        &self,
        cx: &mut Cx,
        chr: &Chr,
    ) -> Result<Option<Rc<VehiclePartObject>>, Fail> {
        let [chr_x, chr_y, chr_z] = chr_xyz(chr)?;
        let (x, y, z) = self.xyz();
        if pz_math::fastfloor(z) != pz_math::fastfloor(chr_z)
            || (x - chr_x).abs() + (y - chr_y).abs() > 5.0
        {
            return Ok(None);
        }
        let script = self.need_script()?;
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let (min_y, max_y) = (com.z - ext.z / 2.0, com.z + ext.z / 2.0);
        for part in self.part_list() {
            if part.window.borrow().is_none() {
                continue;
            }
            let Some(id) = part.get_area() else { continue };
            if !self.is_in_area(cx, Some(&id), chr_x, chr_y) {
                continue;
            }
            let Some(area) = self.get_area(&id) else {
                continue;
            };
            let test = if !(area.y >= max_y) && !(area.y <= min_y) {
                Vector3f::new(0.0, 0.0, area.y)
            } else {
                Vector3f::new(area.x, 0.0, 0.0)
            };
            let to = self.get_world_pos(cx, test);
            let mut v = Vector2::new(to.x - chr_x, to.y - chr_y);
            v.normalize();
            let f = cx.forward_direction(chr)?;
            if v.x * f.x + v.y * f.y > 0.5 {
                return Ok(Some(part));
            }
            break;
        }
        Ok(None)
    }

    /// zombie.vehicles.BaseVehicle.getFacingPosition
    pub fn get_facing_position(&self, cx: &Cx, x: f32, y: f32) -> Result<Vector2, Fail> {
        let p = self.get_local_pos(cx, x, y);
        let script = self.need_script()?;
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        let (x_min, x_max) = (com.x - ext.x / 2.0, com.x + ext.x / 2.0);
        let (y_min, y_max) = (com.z - ext.z / 2.0, com.z + ext.z / 2.0);
        let mut local = Vector3f::default();
        if p.z >= y_min && p.z <= y_max {
            local.z = p.z;
        } else if p.x >= x_min && p.x <= x_max {
            local.x = p.x;
        }
        let w = self.get_world_pos(cx, local);
        Ok(Vector2::new(w.x, w.y))
    }

    /// zombie.vehicles.BaseVehicle.isExitBlocked: `door2` is isExitBlocked2
    pub fn is_exit_blocked(&self, cx: &mut Cx, seat: i32, door2: bool) -> Result<bool, Fail> {
        let outside = if door2 { "outside2" } else { "outside" };
        let inside = self.get_passenger_position(seat, "inside");
        let outside = self.get_passenger_position(seat, outside);
        let (Some(inside), Some(outside)) = (inside, outside) else {
            return Ok(true);
        };
        let mut exit = self.get_passenger_position_world_pos(cx, outside.offset)?;
        if let Some(area) = outside.area.as_ref().filter(|_| !door2) {
            let area = self.get_area(area).ok_or_else(npe)?;
            let p = self.area_position_world_4_player_interact(cx, &area)?;
            (exit.x, exit.y) = (p.x, p.y);
        }
        let seated = self.get_passenger_position_world_pos(cx, inside.offset)?;
        let z = pz_math::fastfloor(self.xyz().2);
        cx.line_clear_collide(
            [seated.x, seated.y],
            [exit.x, exit.y],
            z,
            self,
            false,
            false,
        )
    }
    /// zombie.vehicles.BaseVehicle.isPassengerUseDoor2
    pub fn is_passenger_use_door2(&self, cx: &Cx, chr: &Chr, seat: i32) -> Result<bool, Fail> {
        let Some(p) = self.get_passenger_position(seat, "outside2") else {
            return Ok(false);
        };
        let w = self.get_passenger_position_world_pos(cx, p.offset)?;
        let [x, y, z] = chr_xyz(chr)?;
        let (dx, dy, dz) = (w.x - x, w.y - y, w.z - z);
        Ok((dx * dx + dy * dy + dz * dz).sqrt() < 2.0)
    }

    // ---- transform ----

    /// zombie.vehicles.BaseVehicle.setWorldTransform
    pub fn set_world_transform(&self, cx: &Cx, t: Transform) {
        self.jni_transform.set(t);
        let o = cx.world().offset.get();
        cx.world().call(BulletCall::Teleport {
            id: self.vehicle_id.get(),
            at: [t.origin.x + o[0], t.origin.z + o[1], t.origin.y],
            rotation: t.get_rotation().to_array(),
        });
    }
    /// zombie.vehicles.BaseVehicle.flipUpright
    pub fn flip_upright(&self, cx: &Cx) {
        let mut t = self.jni_transform.get();
        let mut q = Quaternionf::default();
        q.set_angle_axis(0.0, 0.0, 1.0, 0.0);
        t.set_rotation(&q);
        self.set_world_transform(cx, t);
    }
    /// zombie.vehicles.BaseVehicle.getAngleX, getAngleY, getAngleZ
    pub fn get_angles(&self) -> [f32; 3] {
        let v = self.jni_transform.get().get_rotation();
        let v = v.get_euler_angles_xyz();
        let deg = 180.0 / std::f32::consts::PI;
        [v.x * deg, v.y * deg, v.z * deg]
    }
    /// zombie.vehicles.BaseVehicle.setAngles
    pub fn set_angles(&self, cx: &Cx, x: f32, y: f32, z: f32) {
        let now = self.get_angles();
        if x as i32 != now[0] as i32 || y as i32 != now[1] as i32 || z != now[2] as i32 as f32 {
            self.poly.set(None);
            let rad = (std::f64::consts::PI / 180.0) as f32;
            let q = Quaternionf::rotation_xyz(x * rad, y * rad, z * rad);
            let mut t = self.jni_transform.get();
            t.set_rotation(&q);
            self.set_world_transform(cx, t);
        }
    }
    pub fn get_forward_vector(&self) -> Vector3f {
        self.jni_transform.get().basis.get_column(2)
    }
    /// zombie.vehicles.BaseVehicle.getUpVectorDot
    pub fn get_up_vector_dot(&self) -> f32 {
        self.jni_transform.get().basis.get_column(1).y
    }
    pub fn is_point_left_of_center(&self, x: f32, y: f32) -> bool {
        let f = self.get_forward_vector();
        let (px, py, _) = self.xyz();
        is_left(px, py, px + f.x, py + f.z, x, y) < 0.0
    }
    /// zombie.vehicles.BaseVehicle.isPositionOnLeftOrRight
    pub fn is_position_on_left_or_right(&self, cx: &Cx, x: f32, y: f32) -> bool {
        let Some(script) = self.script() else {
            return false;
        };
        let v = self.get_local_pos(cx, x, y);
        let (ext, com) = (script.extents, script.center_of_mass_offset);
        v.x < (com.x - ext.x / 2.0) * 0.98 || v.x > (com.x + ext.x / 2.0) * 0.98
    }

    // ---- speed ----

    /// zombie.vehicles.BaseVehicle.getCurrentSpeedKmHour
    pub fn get_current_speed_km_hour(&self) -> f32 {
        if self.physics.get() && !self.physics_enable.get() {
            self.jni_speed.set(0.0);
        }
        self.jni_speed.get()
    }
    pub fn get_current_absolute_speed_km_hour(&self) -> f32 {
        self.get_current_speed_km_hour().abs()
    }
    pub fn get_speed_2d(&self) -> f32 {
        let v = self.jni_linear_velocity.get();
        f64::from(v.x * v.x + v.z * v.z).sqrt() as f32
    }
    /// zombie.vehicles.BaseVehicle.isStopped
    pub fn is_stopped(&self) -> bool {
        self.get_current_absolute_speed_km_hour() < 0.8 && !self.controller.is_gas_pedal_pressed()
    }
    /// zombie.vehicles.BaseVehicle.getCurrentSpeedForRegulator
    pub fn get_current_speed_for_regulator(&self) -> f32 {
        let v = f64::from(self.get_current_speed_km_hour() / 5.0).floor();
        (5.0 * v).max(5.0) as f32
    }
    /// zombie.vehicles.BaseVehicle.isAtRest
    pub fn is_at_rest(&self, cx: &Cx) -> bool {
        if !self.physics.get() {
            return true;
        }
        if !self.impulses.borrow().is_empty()
            || self.controller.engine_force.get().abs() >= 0.01
            || self.get_speed_2d() >= 0.025
            || self.jni_linear_velocity.get().y.abs() >= 0.5
        {
            return false;
        }
        let (x, y, z) = self.square_at();
        match cx.square(x, y, z) {
            Some(s) if s.has_floor => {
                let height = self.jni_transform.get().origin.y / 2.44949 - z as f32;
                !(height > 0.2)
            }
            _ => false,
        }
    }
    /// zombie.vehicles.BaseVehicle.isDoingOffroad
    pub fn is_doing_offroad(&self, cx: &Cx) -> bool {
        let (x, y, z) = self.square_at();
        let floor = cx.square(x, y, z).and_then(|s| s.floor);
        floor.is_some_and(|name| {
            !name.contains("carpentry_02")
                && !name.contains("blends_street")
                && !name.contains("floors_exterior_street")
        })
    }
    /// zombie.vehicles.BaseVehicle.isInForest
    pub fn is_in_forest(&self, cx: &Cx) -> bool {
        let (x, y, z) = self.square_at();
        let zone = cx.square(x, y, z).and_then(|_| cx.zone_type(x, y, z));
        matches!(zone.as_deref(), Some("Forest" | "DeepForest" | "FarmLand"))
    }
    /// zombie.vehicles.BaseVehicle.getOffroadEfficiency
    pub fn get_offroad_efficiency(&self, cx: &Cx) -> f32 {
        let e = self.script().map_or(0.0, |s| s.offroad_efficiency);
        if self.is_in_forest(cx) {
            e * 1.5
        } else {
            e * 2.0
        }
    }
    /// The name of the VehicleZone under the vehicle (`IsoMetaGrid.getVehicleZoneAt(...).name`)
    fn vehicle_zone_name(&self, cx: &Cx) -> Option<String> {
        let (x, y, z) = self.square_at();
        cx.vehicle_zone_name(x, y, z)
    }
    /// zombie.vehicles.BaseVehicle.shouldNotHaveLoot
    pub fn should_not_have_loot(&self, cx: &Cx) -> bool {
        let zone = self.vehicle_zone_name(cx);
        matches!(zone.as_deref(), Some("junkyard" | "luxuryDealership"))
    }
    /// zombie.vehicles.BaseVehicle.isInTrafficJam
    pub fn is_in_traffic_jam(&self, cx: &Cx) -> bool {
        let zone = self.vehicle_zone_name(cx);
        zone.is_some_and(|n| n.contains("trafficjam") || n.contains("burnt"))
    }
}

/// zombie.core.math.PZMath.isLeft
pub fn is_left(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)
}
