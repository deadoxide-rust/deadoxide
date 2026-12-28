//! zombie.vehicles.QuadranglesIntersection
use crate::zombie::iso::vector2::Vector2;

/// zombie.vehicles.QuadranglesIntersection.IsQuadranglesAreIntersected
pub fn is_quadrangles_are_intersected(q1: &[Vector2; 4], q2: &[Vector2; 4]) -> bool {
    for i in 0..4 {
        for j in 0..4 {
            if line_intersection(&q1[i], &q1[(i + 1) % 4], &q2[j], &q2[(j + 1) % 4]) {
                return true;
            }
        }
    }
    is_point_in_triangle(&q1[0], &q2[0], &q2[1], &q2[2])
        || is_point_in_triangle(&q1[0], &q2[0], &q2[2], &q2[3])
        || is_point_in_triangle(&q2[0], &q1[0], &q1[1], &q1[2])
        || is_point_in_triangle(&q2[0], &q1[0], &q1[2], &q1[3])
}

/// zombie.vehicles.QuadranglesIntersection.det
fn det(a: f32, b: f32, c: f32, d: f32) -> f32 {
    a * d - b * c
}

/// zombie.vehicles.QuadranglesIntersection.between: `min(a, b)` is a float compared with a double sum.
fn between(a: f32, b: f32, c: f64) -> bool {
    let e = f64::from(0.001f32);
    f64::from(a.min(b)) <= c + e && c <= f64::from(a.max(b) + 0.001)
}

/// zombie.vehicles.QuadranglesIntersection.intersect_1
fn intersect_1(a1: f32, b1: f32, c1: f32, d1: f32) -> bool {
    let (a, b) = if a1 > b1 { (b1, a1) } else { (a1, b1) };
    let (c, d) = if c1 > d1 { (d1, c1) } else { (c1, d1) };
    a.max(c) <= b.min(d)
}

/// zombie.vehicles.QuadranglesIntersection.lineIntersection
pub fn line_intersection(
    start1: &Vector2,
    end1: &Vector2,
    start2: &Vector2,
    end2: &Vector2,
) -> bool {
    let a1 = start1.y - end1.y;
    let b1 = end1.x - start1.x;
    let c1 = -a1 * start1.x - b1 * start1.y;
    let a2 = start2.y - end2.y;
    let b2 = end2.x - start2.x;
    let c2 = -a2 * start2.x - b2 * start2.y;
    let zn = det(a1, b1, a2, b2);
    if zn != 0.0 {
        let x = f64::from(-det(c1, b1, c2, b2)) * 1.0 / f64::from(zn);
        let y = f64::from(-det(a1, c1, a2, c2)) * 1.0 / f64::from(zn);
        between(start1.x, end1.x, x)
            && between(start1.y, end1.y, y)
            && between(start2.x, end2.x, x)
            && between(start2.y, end2.y, y)
    } else {
        det(a1, c1, a2, c2) == 0.0
            && det(b1, c1, b2, c2) == 0.0
            && intersect_1(start1.x, end1.x, start2.x, end2.x)
            && intersect_1(start1.y, end1.y, start2.y, end2.y)
    }
}

/// zombie.vehicles.QuadranglesIntersection.IsPointInTriangle
pub fn is_point_in_triangle(p: &Vector2, t1: &Vector2, t2: &Vector2, t3: &Vector2) -> bool {
    let d1 = (t1.x - p.x) * (t2.y - t1.y) - (t2.x - t1.x) * (t1.y - p.y);
    let d2 = (t2.x - p.x) * (t3.y - t2.y) - (t3.x - t2.x) * (t2.y - p.y);
    let d3 = (t3.x - p.x) * (t1.y - t3.y) - (t1.x - t3.x) * (t3.y - p.y);
    d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0 || d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, y: f32, half: f32) -> [Vector2; 4] {
        [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
            .map(|(a, b)| Vector2::new(x + a * half, y + b * half))
    }

    #[test]
    fn crossing_inside_and_apart() {
        let a = square(0.0, 0.0, 1.0);
        assert!(is_quadrangles_are_intersected(&a, &square(1.5, 0.0, 1.0)));
        assert!(is_quadrangles_are_intersected(&a, &square(0.0, 0.0, 0.2)));
        assert!(!is_quadrangles_are_intersected(&a, &square(3.0, 0.0, 0.9)));
    }
}
