//! zombie.worldMap.Rasterize: the grid cells a triangle covers (the world map's visible cells and pyramid tiles).

/// zombie.worldMap.Rasterize.Edge: an edge with its ends ordered by y.
#[derive(Clone, Copy, Default, Debug)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dx: f32,
    dy: f32,
}

impl Edge {
    /// zombie.worldMap.Rasterize.Edge.init
    fn init(x0: f32, y0: f32, x1: f32, y1: f32) -> Edge {
        let (x0, y0, x1, y1) = if y0 > y1 {
            (x1, y1, x0, y0)
        } else {
            (x0, y0, x1, y1)
        };
        Edge {
            x0,
            y0,
            x1,
            y1,
            dx: x1 - x0,
            dy: y1 - y0,
        }
    }
}

/// zombie.worldMap.Rasterize.scanLine
fn scan_line(x0: i32, x1: i32, y: i32, s: &mut impl FnMut(i32, i32)) {
    for x in x0..x1 {
        s(x, y);
    }
}

/// zombie.worldMap.Rasterize.scanSpan (`m0`/`m1` are float quotients widened to double, as in the original).
fn scan_span(mut e0: Edge, mut e1: Edge, min: i32, max: i32, s: &mut impl FnMut(i32, i32)) {
    let y0 = f64::from(min).max(f64::from(e1.y0).floor()) as i32;
    let y1 = f64::from(max).min(f64::from(e1.y1).ceil()) as i32;
    if e0.x0 == e1.x0 && e0.y0 == e1.y0 {
        if e0.x0 + e1.dy / e0.dy * e0.dx < e1.x1 {
            std::mem::swap(&mut e0, &mut e1);
        }
    } else if e0.x1 - e1.dy / e0.dy * e0.dx < e1.x0 {
        std::mem::swap(&mut e0, &mut e1);
    }
    let m0 = f64::from(e0.dx / e0.dy);
    let m1 = f64::from(e1.dx / e1.dy);
    let d0 = if e0.dx > 0.0 { 1.0 } else { 0.0 };
    let d1 = if e1.dx < 0.0 { 1.0 } else { 0.0 };
    for y in y0..y1 {
        let x0 = m0 * 0f64.max(f64::from(e0.dy).min(f64::from(y) + d0 - f64::from(e0.y0)))
            + f64::from(e0.x0);
        let x1 = m1 * 0f64.max(f64::from(e1.dy).min(f64::from(y) + d1 - f64::from(e1.y0)))
            + f64::from(e1.x0);
        scan_line(x1.floor() as i32, x0.ceil() as i32, y, s);
    }
}

/// zombie.worldMap.Rasterize.scanTriangle: every cell (x, y) the triangle touches, rows clamped to `min..max`.
#[allow(clippy::too_many_arguments)]
pub fn scan_triangle(
    xa: f32,
    ya: f32,
    xb: f32,
    yb: f32,
    xc: f32,
    yc: f32,
    min: i32,
    max: i32,
    s: &mut impl FnMut(i32, i32),
) {
    let mut ab = Edge::init(xa, ya, xb, yb);
    let mut bc = Edge::init(xb, yb, xc, yc);
    let mut ca = Edge::init(xc, yc, xa, ya);
    if ab.dy > ca.dy {
        std::mem::swap(&mut ab, &mut ca);
    }
    if bc.dy > ca.dy {
        std::mem::swap(&mut bc, &mut ca);
    }
    if ab.dy > 0.0 {
        scan_span(ca, ab, min, max, s);
    }
    if bc.dy > 0.0 {
        scan_span(ca, bc, min, max, s);
    }
}
