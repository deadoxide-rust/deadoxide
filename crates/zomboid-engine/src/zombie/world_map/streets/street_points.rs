//! zombie.worldMap.streets.StreetPoints, ClosestPoint and PointOn.
use std::cell::Cell;

use crate::zombie::core::math::pz_math;
use crate::zombie::world_map::ui_world_map::UIWorldMap;

/// Java's `Float.MIN_VALUE`: the smallest positive float.
const JAVA_FLOAT_MIN_VALUE: f32 = f32::from_bits(1);

/// zombie.iso.IsoUtils.DistanceTo
pub(super) fn distance_to(from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let (dx, dy) = (f64::from(to_x - from_x), f64::from(to_y - from_y));
    (dx * dx + dy * dy).sqrt() as f32
}

/// org.joml.Vector2f.length(x, y)
pub(super) fn length(x: f32, y: f32) -> f32 {
    f64::from(x * x + y * y).sqrt() as f32
}

/// zombie.core.math.PZMath.closestPointOnLineSegment: the distance squared, and the closest point.
pub(super) fn closest_point_on_line_segment(
    [x1, y1]: [f32; 2],
    [x2, y2]: [f32; 2],
    [px, py]: [f32; 2],
    endpoint_snap_epsilon: f64,
) -> (f64, [f32; 2]) {
    let dx = f64::from(x2 - x1);
    let dy = f64::from(y2 - y1);
    let dist_sq = |x: f64, y: f64| {
        let (ddx, ddy) = (f64::from(px) - x, f64::from(py) - y);
        ddx * ddx + ddy * ddy
    };
    let segment_length_squared = dx * dx + dy * dy;
    if segment_length_squared < 1.0e-12 {
        // `double ddx = px - x1`: a float subtraction
        let (ddx, ddy) = (f64::from(px - x1), f64::from(py - y1));
        return (ddx * ddx + ddy * ddy, [x1, y1]);
    }
    let u = (f64::from(px - x1) * dx + f64::from(py - y1) * dy) / segment_length_squared;
    if u <= endpoint_snap_epsilon {
        let (ddx, ddy) = (f64::from(px - x1), f64::from(py - y1));
        (ddx * ddx + ddy * ddy, [x1, y1])
    } else if u >= 1.0 - endpoint_snap_epsilon {
        let (ddx, ddy) = (f64::from(px - x2), f64::from(py - y2));
        (ddx * ddx + ddy * ddy, [x2, y2])
    } else {
        let xu = f64::from(x1) + u * dx;
        let yu = f64::from(y1) + u * dy;
        (dist_sq(xu, yu), [xu as f32, yu as f32])
    }
}

/// zombie.worldMap.streets.ClosestPoint
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClosestPoint {
    pub x: f32,
    pub y: f32,
    pub dist_sq: f32,
    pub distance_from_start: f32,
    pub index: i32,
}

/// zombie.worldMap.streets.PointOn
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointOn {
    pub x: f32,
    pub y: f32,
    pub world_x: f32,
    pub world_y: f32,
    pub segment: i32,
    pub dist_from_segment_start: f32,
    pub distance_from_start: f32,
}

/// zombie.worldMap.streets.StreetPoints: x, y pairs and their lazily computed bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct StreetPoints {
    pub data: Vec<f32>,
    /// minX, minY, maxX, maxY; minX == Float.MAX_VALUE: not computed
    bounds: Cell<[f32; 4]>,
}

impl Default for StreetPoints {
    fn default() -> Self {
        StreetPoints {
            data: Vec::new(),
            bounds: Cell::new([f32::MAX, 0.0, 0.0, 0.0]),
        }
    }
}

impl StreetPoints {
    pub fn from_data(data: Vec<f32>) -> StreetPoints {
        StreetPoints {
            data,
            ..StreetPoints::default()
        }
    }
    /// zombie.worldMap.streets.StreetPoints.numPoints
    pub fn num_points(&self) -> usize {
        self.data.len() / 2
    }
    /// zombie.worldMap.streets.StreetPoints.add(x, y)
    pub fn add(&mut self, x: f32, y: f32) {
        self.data.push(x);
        self.data.push(y);
    }
    pub fn get_x(&self, index: usize) -> f32 {
        self.data[index * 2]
    }
    pub fn get_y(&self, index: usize) -> f32 {
        self.data[index * 2 + 1]
    }
    pub fn get_min_x(&self) -> f32 {
        self.calculate_bound_if_needed()[0]
    }
    pub fn get_min_y(&self) -> f32 {
        self.calculate_bound_if_needed()[1]
    }
    pub fn get_max_x(&self) -> f32 {
        self.calculate_bound_if_needed()[2]
    }
    pub fn get_max_y(&self) -> f32 {
        self.calculate_bound_if_needed()[3]
    }
    /// zombie.worldMap.streets.StreetPoints.invalidateBounds
    pub fn invalidate_bounds(&self) {
        let mut b = self.bounds.get();
        b[0] = f32::MAX;
        self.bounds.set(b);
    }
    /// zombie.worldMap.streets.StreetPoints.calculateBoundIfNeeded
    fn calculate_bound_if_needed(&self) -> [f32; 4] {
        if self.bounds.get()[0] == f32::MAX {
            self.calculate_bounds();
        }
        self.bounds.get()
    }
    /// zombie.worldMap.streets.StreetPoints.calculateBounds; the maxima start at Float.MIN_VALUE, as in the original
    pub fn calculate_bounds(&self) {
        let [mut min_x, mut min_y] = [f32::MAX; 2];
        let [mut max_x, mut max_y] = [JAVA_FLOAT_MIN_VALUE; 2];
        for i in 0..self.num_points() {
            let (px, py) = (self.get_x(i), self.get_y(i));
            min_x = pz_math::min(min_x, px);
            min_y = pz_math::min(min_y, py);
            max_x = pz_math::max(max_x, px);
            max_y = pz_math::max(max_y, py);
        }
        self.bounds.set([min_x, min_y, max_x, max_y]);
    }
    /// zombie.worldMap.streets.StreetPoints.isClockwise
    pub fn is_clockwise(&self) -> bool {
        let mut sum = 0.0f32;
        let n = self.num_points();
        for i in 0..n {
            let (p1x, p1y) = (self.get_x(i), self.get_y(i));
            let (p2x, p2y) = (self.get_x((i + 1) % n), self.get_y((i + 1) % n));
            sum += (p2x - p1x) * (p2y + p1y);
        }
        f64::from(sum) > 0.0
    }
    /// zombie.worldMap.streets.StreetPoints.setReverse, into a new list
    pub fn reversed(&self) -> StreetPoints {
        let mut data = Vec::with_capacity(self.data.len());
        for i in (0..self.num_points()).rev() {
            data.push(self.get_x(i));
            data.push(self.get_y(i));
        }
        StreetPoints::from_data(data)
    }
    /// zombie.worldMap.streets.StreetPoints.calculateLength(UIWorldMap): in UI pixels
    pub fn calculate_length_ui(&self, ui: &UIWorldMap) -> f32 {
        let mut total = 0.0f32;
        for i in 0..self.num_points().saturating_sub(1) {
            let (x1, y1) = (self.get_x(i), self.get_y(i));
            let (x2, y2) = (self.get_x(i + 1), self.get_y(i + 1));
            total += distance_to(
                ui.api_world_to_ui_x(x1, y1),
                ui.api_world_to_ui_y(x1, y1),
                ui.api_world_to_ui_x(x2, y2),
                ui.api_world_to_ui_y(x2, y2),
            );
        }
        total
    }
    /// zombie.worldMap.streets.StreetPoints.calculateLength(): in squares
    pub fn calculate_length(&self) -> f32 {
        let mut total = 0.0f32;
        for i in 0..self.num_points().saturating_sub(1) {
            total += distance_to(
                self.get_x(i),
                self.get_y(i),
                self.get_x(i + 1),
                self.get_y(i + 1),
            );
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_length_and_reverse_of_an_l() {
        let p = StreetPoints::from_data(vec![0.0, 0.0, 3.0, 4.0, 3.0, 10.0]);
        assert_eq!((p.get_min_x(), p.get_max_y()), (0.0, 10.0));
        assert_eq!(p.calculate_length(), 11.0);
        assert_eq!(p.reversed().data, [3.0, 10.0, 3.0, 4.0, 0.0, 0.0]);
    }

    #[test]
    fn the_closest_point_is_clamped_to_the_segment() {
        let at = |p| closest_point_on_line_segment([0.0, 0.0], [10.0, 0.0], p, 0.0);
        assert_eq!(at([4.0, 3.0]), (9.0, [4.0, 0.0]));
        assert_eq!(at([13.0, 4.0]), (25.0, [10.0, 0.0]));
    }
}
