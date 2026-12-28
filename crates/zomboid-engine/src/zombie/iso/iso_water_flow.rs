//! zombie.iso.IsoWaterFlow: the direction and speed of the rivers, and the shore flag of the water, from the map's
//! "WaterFlow" and "WaterZone" objects. NOT PORTED: getFlow and the nearest-point searches of WaterFlowLookup (what
//! the water shader reads); nothing here calls them yet.
use crate::java;

/// zombie.iso.WaterFlowObject: a point of WaterFlowLookup's k-d tree; the children are indices into
/// `IsoWaterFlow::points`.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterFlowObject {
    pub x: i32,
    pub y: i32,
    pub radians: f32,
    pub speed: f32,
    pub kd_left: Option<usize>,
    pub kd_right: Option<usize>,
}

/// The statics of zombie.iso.IsoWaterFlow. The tree of `LOOKUP` is rooted at the first point.
#[derive(Clone, Debug, Default)]
pub struct IsoWaterFlow {
    pub points: Vec<WaterFlowObject>,
    /// x1, y1, x2, y2, shore, waterGround (m00..m12 of the original's Matrix3f)
    pub zones: Vec<[f32; 6]>,
}

impl IsoWaterFlow {
    /// zombie.iso.IsoWaterFlow.addFlow, with zombie.iso.WaterFlowLookup.insert.
    pub fn add_flow(&mut self, x: f32, y: f32, flow: f32, speed: f32) {
        let mut degrees = 360i32.wrapping_sub(flow as i32).wrapping_sub(45) % 360;
        if degrees < 0 {
            degrees += 360;
        }
        let point = WaterFlowObject {
            x: x as i32,
            y: y as i32,
            radians: f64::from(degrees).to_radians() as f32,
            speed,
            kd_left: None,
            kd_right: None,
        };
        let (px, py, new) = (point.x, point.y, self.points.len());
        self.points.push(point);
        if new == 0 {
            return;
        }
        let (mut node, mut compare_x) = (0, true);
        loop {
            let n = &mut self.points[node];
            let left = if compare_x { px < n.x } else { py < n.y };
            let child = if left {
                &mut n.kd_left
            } else {
                &mut n.kd_right
            };
            match *child {
                Some(c) => node = c,
                None => {
                    *child = Some(new);
                    return;
                }
            }
            compare_x = !compare_x;
        }
    }

    /// zombie.iso.IsoWaterFlow.addZone: an invalid zone is logged and added all the same.
    pub fn add_zone(&mut self, zone: [f32; 6], log: &mut Vec<String>) {
        let [x1, y1, x2, y2, shore, _] = zone;
        if x1 > x2 || y1 > y2 || shore > 1.0 {
            let f = java::float_to_string;
            log.push(format!(
                "ERROR IsoWaterFlow: Invalid waterzone ({}, {}, {}, {})",
                f(x1),
                f(y1),
                f(x2),
                f(y2)
            ));
        }
        self.zones.push(zone);
    }

    /// zombie.iso.IsoWaterFlow.getShore: the first zone holding the square, else 1.
    pub fn get_shore(&self, x: i32, y: i32) -> i32 {
        let (x, y) = (x as f32, y as f32);
        self.zones
            .iter()
            .find(|z| z[0] <= x && z[2] >= x && z[1] <= y && z[3] >= y)
            .map_or(1, |z| z[4] as i32)
    }
}
