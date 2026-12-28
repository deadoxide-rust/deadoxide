//! zombie.iso.weather.fog.ImprovedFog: the fog of the exterior ground, rows of rectangles through a noise shader
//! (`fog.frag`). The values and the rectangles; the drawing of ImprovedFogDrawer is the caller's. The statics it reads
//! (climate, GameTime, camera, player) are arguments. NOT PORTED: the editing setters, the debug switches, split screen.
use crate::zombie::iso::weather::climate_manager::{ClimateManager, COLOR_NEW_FOG};
use crate::zombie::iso::weather::fx::stepped_update_float::SteppedUpdateFloat;

const MIN_X_OFFSET: i32 = -2;
const MAX_X_OFFSET: i32 = 12;
const MAX_Y_OFFSET: i32 = -5;

/// ImprovedFog.offsets
const OFFSETS: [f32; 30] = [
    0.3, 0.8, 0.0, 0.6, 0.3, 0.1, 0.5, 0.9, 0.2, 0.0, 0.7, 0.1, 0.4, 0.2, 0.5, 0.3, 0.8, 0.4, 0.9,
    0.5, 0.8, 0.4, 0.7, 0.2, 0.0, 0.6, 0.1, 0.6, 0.9, 0.7,
];

/// zombie.iso.weather.fog.ImprovedFog's statics (`climateManager` is the caller's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImprovedFog {
    pub fog_intensity: SteppedUpdateFloat,
    pub base_alpha: f32,
    pub scaling_x: f32,
    pub scaling_y: f32,
    pub color: [f32; 3],
    pub high_quality: bool,
    pub top_alpha_height: f32,
    pub bottom_alpha_height: f32,
    pub octaves: f32,
    pub second_layer_alpha: f32,
    pub render_every_x_row: i32,
}

impl Default for ImprovedFog {
    fn default() -> Self {
        ImprovedFog {
            fog_intensity: SteppedUpdateFloat::new(0.0, 0.005, 0.0, 1.0),
            base_alpha: 0.0,
            scaling_x: 1.0,
            scaling_y: 1.0,
            color: [1.0; 3],
            high_quality: true,
            top_alpha_height: 0.38,
            bottom_alpha_height: 0.24,
            octaves: 6.0,
            second_layer_alpha: 0.5,
            render_every_x_row: 1,
        }
    }
}

/// Where the player of the camera is, for `startRender`.
#[derive(Clone, Copy, Debug)]
pub struct FogPlayer {
    /// `player.getVehicle() != null`
    pub in_vehicle: bool,
    /// `player.isInARoom()`
    pub in_a_room: bool,
    /// `WeatherPeriod.isRunning() && (isTropicalStorm() || isThunderStorm())`
    pub storm: bool,
}

/// The camera's `getOffX/getOffY` and offscreen size.
#[derive(Clone, Copy, Debug)]
pub struct FogCamera {
    pub off_x: f32,
    pub off_y: f32,
    pub offscreen_width: i32,
    pub offscreen_height: i32,
}

/// One ImprovedFogDrawer.addRectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogQuad {
    /// sx, sy, ex, ey in offscreen pixels
    pub rect: [f32; 4],
    /// u0, v0, u1, v1
    pub uv: [f32; 4],
    pub offset: f32,
    pub depth_bottom: f32,
    pub depth_top: f32,
    pub layer_alpha: f32,
    pub z: i32,
}

impl ImprovedFog {
    /// zombie.iso.weather.fog.ImprovedFog.init, `climate_fog`: `ClimateManager.getInstance().getFogIntensity()`
    pub fn init(&mut self, climate_fog: f32) {
        self.fog_intensity.set_target(climate_fog);
        self.fog_intensity.override_current_value(climate_fog);
        self.base_alpha = self.fog_intensity.value();
    }

    /// zombie.iso.weather.fog.ImprovedFog.update. `multiplier`: GameTime.getMultiplier
    pub fn update(&mut self, climate: &FogClimate, multiplier: f32, fog_quality: i32) {
        self.high_quality = fog_quality == 0;
        self.fog_intensity.set_target(climate.fog_intensity);
        self.fog_intensity.update(multiplier);
        self.base_alpha = self.fog_intensity.value();
        if self.high_quality {
            self.render_every_x_row = 1;
            self.top_alpha_height = 0.38;
            self.bottom_alpha_height = 0.24;
            self.octaves = 6.0;
            self.second_layer_alpha = 0.5;
        } else {
            self.render_every_x_row = 2;
            self.top_alpha_height = 0.32;
            self.bottom_alpha_height = 0.32;
            self.octaves = 3.0;
            self.second_layer_alpha = 1.0;
        }
        self.color = climate.color;
        if self.base_alpha <= 0.0 {
            self.scaling_x = 0.0;
            self.scaling_y = 0.0;
        } else {
            let mut rad = f64::from(climate.wind_angle_radians);
            rad -= std::f64::consts::PI * 3.0 / 4.0;
            rad = std::f64::consts::PI - rad;
            self.scaling_x += rad.cos() as f32 * climate.wind_intensity * multiplier;
            self.scaling_y += rad.sin() as f32 * climate.wind_intensity * multiplier;
        }
    }

    /// The circle of thinner fog around the player that ImprovedFog.startRender sets: alphaCircleAlpha, alphaCircleRad.
    pub fn alpha_circle(&self, player: &FogPlayer) -> (f32, f32) {
        let pick = |high: f32, low: f32| if self.high_quality { high } else { low };
        if player.in_vehicle {
            (0.0, pick(2.0, 2.6))
        } else if player.in_a_room {
            (0.0, pick(1.25, 1.5))
        } else {
            let mut rad = pick(2.5, 3.0);
            if player.storm {
                rad *= 0.6;
            }
            (pick(0.1, 0.16), rad)
        }
    }

    /// zombie.iso.fboRenderChunk.FBORenderCell.renderFog over ImprovedFog.startRender, renderRowsBehind and endRender:
    /// the rectangles of the levels 0 and 1. The original goes through the rows as it meets the squares drawn, but it
    /// only collects the rectangles, so one pass to the end gives the same list. `indoors`: a square that exists and is
    /// not exterior or is in a room. `depth`: IsoDepthHelper.getSquareDepthData(...).depthStart around the player.
    pub fn rectangles(
        &self,
        cam: &FogCamera,
        fog_quality: i32,
        player: &FogPlayer,
        indoors: impl Fn(i32, i32, i32) -> bool,
        depth: impl Fn(f32, f32, i32) -> f32,
    ) -> Vec<FogQuad> {
        let mut out = Vec::new();
        for z in 0..=1 {
            if self.base_alpha <= 0.0 || fog_quality == 2 || (player.in_a_room && z > 0) {
                continue;
            }
            let (x2, y2) = (cam.offscreen_width as f32, cam.offscreen_height as f32);
            let min_y = cam.y_to_iso(0.0, 0.0, z).floor() as i32;
            let mut max_y = cam.y_to_iso(x2, y2, z).floor() as i32;
            let mut min_x = cam.x_to_iso(0.0, 0.0, z).floor() as i32;
            let mut max_x = cam.x_to_iso(x2, y2, z).floor() as i32;
            min_x += MIN_X_OFFSET;
            max_x += MAX_X_OFFSET;
            max_y += MAX_Y_OFFSET;
            let rows = max_x - min_x;
            let mut row_len = rows;
            if min_y != max_y {
                row_len = rows + (min_y - max_y).abs();
            }

            let mut iter = RectangleIterator::new(rows, row_len);
            let mut started: Option<(i32, i32)> = None;
            let mut last_row = i32::MAX;
            let mut last = (0, 0);
            while let Some((vx, vy)) = iter.next() {
                let (x, y) = (vx + min_x, vy + min_y);
                let row = x + y;
                if row != last_row {
                    if let Some(start) = started.take() {
                        self.segment(cam, start, last, z, &depth, &mut out);
                    }
                    last_row = row;
                }
                if !indoors(x, y, z) {
                    started.get_or_insert((x, y));
                } else if let Some(start) = started.take() {
                    self.segment(cam, start, last, z, &depth, &mut out);
                }
                last = (x, y);
            }
            if let Some(start) = started.take() {
                self.segment(cam, start, last, z, &depth, &mut out);
            }
        }
        out
    }

    /// zombie.iso.weather.fog.ImprovedFog.renderFogSegment
    fn segment(
        &self,
        cam: &FogCamera,
        start: (i32, i32),
        end: (i32, i32),
        z: i32,
        depth: &impl Fn(f32, f32, i32) -> f32,
        out: &mut Vec<FogQuad>,
    ) {
        let row = start.0 + start.1;
        if row % self.render_every_x_row != 0 {
            return;
        }
        let (mut sx, mut sy) = cam.to_screen_exact(start, z);
        let (mut ex, ey) = cam.to_screen_exact(end, z);
        sx -= 64.0;
        sy -= 160.0;
        ex += 64.0;
        let width_tiles = (ex - sx) / 128.0;
        let uv_offset = (start.0 % 6) as f32 / 6.0;
        let u1 = width_tiles / 6.0 + uv_offset;
        let mid = (sx + (ex - sx) / 2.0, sy + (ey - sy) / 2.0);
        let xm = cam.x_to_iso(mid.0, mid.1, z) + 1.5;
        let ym = cam.y_to_iso(mid.0, mid.1, z) + 1.5;
        let far_z = depth(xm - 1.0, ym - 1.0, z);
        let front_z = depth(xm, ym, z);
        let far_z2 = depth(xm - 1.0, ym - 1.0, z + 1);
        let front_z2 = depth(xm, ym, z + 1);
        let calc_z = far_z - front_z + front_z;
        let calc_z2 = far_z2 - front_z2 + front_z2;
        let calc = calc_z2 - calc_z + calc_z;
        out.push(FogQuad {
            rect: [sx, sy, ex, sy + 192.0],
            uv: [uv_offset, 0.0, u1, 1.0],
            offset: OFFSETS[row.unsigned_abs() as usize % OFFSETS.len()],
            depth_bottom: calc,
            depth_top: calc - (ey - sy) / 96.0 * 0.0028867084 * 0.6,
            layer_alpha: if z > 0 { self.second_layer_alpha } else { 1.0 },
            z,
        });
    }
}

/// What ImprovedFog.update reads of the ClimateManager.
#[derive(Clone, Copy, Debug)]
pub struct FogClimate {
    pub fog_intensity: f32,
    /// getColorNewFog().getExterior()
    pub color: [f32; 3],
    pub wind_angle_radians: f32,
    pub wind_intensity: f32,
}

impl FogClimate {
    pub fn of(cm: &ClimateManager) -> Self {
        use crate::zombie::iso::weather::climate_manager as c;
        let float = |id| cm.get_climate_float(id).get_final_value();
        let e = cm.get_climate_color(COLOR_NEW_FOG).final_value.exterior;
        FogClimate {
            fog_intensity: float(c::FLOAT_FOG_INTENSITY),
            color: [e[0], e[1], e[2]],
            wind_angle_radians: f64::from(wind_angle_degrees(float(c::FLOAT_WIND_ANGLE_INTENSITY)))
                .to_radians() as f32,
            wind_intensity: float(c::FLOAT_WIND_INTENSITY),
        }
    }
}

/// zombie.iso.weather.ClimateManager.getWindAngleDegrees, from `windAngleIntensity.finalValue`
fn wind_angle_degrees(intensity: f32) -> f32 {
    use crate::zombie::iso::weather::climate_manager::lerp;
    let mut angle = if intensity > 0.0 {
        lerp(intensity, 45.0, 225.0)
    } else if intensity > -0.25 {
        lerp(intensity.abs(), 45.0, 0.0)
    } else {
        lerp(intensity.abs() - 0.25, 360.0, 180.0)
    };
    if angle > 360.0 {
        angle -= 360.0;
    }
    if angle < 0.0 {
        angle += 360.0;
    }
    angle
}

impl FogCamera {
    /// zombie.iso.IsoUtils.XToIso
    fn x_to_iso(&self, x: f32, y: f32, floor: i32) -> f32 {
        let (px, py) = (x + self.off_x, y + self.off_y);
        (px + 2.0 * py) / 128.0 + 3.0 * floor as f32
    }

    /// zombie.iso.IsoUtils.YToIso
    fn y_to_iso(&self, x: f32, y: f32, floor: i32) -> f32 {
        let (px, py) = (x + self.off_x, y + self.off_y);
        (px - 2.0 * py) / -128.0 + 3.0 * floor as f32
    }

    /// zombie.iso.IsoUtils.XToScreenExact, YToScreenExact
    #[allow(clippy::wrong_self_convention)]
    fn to_screen_exact(&self, (x, y): (i32, i32), z: i32) -> (f32, f32) {
        let (x, y) = (x as f32, y as f32);
        let sx = x * 64.0 - y * 64.0;
        let sy = y * 32.0 + x * 32.0 + (0.0 - z as f32) * 192.0;
        (sx - self.off_x, sy - self.off_y)
    }
}

/// zombie.iso.weather.fog.ImprovedFog.RectangleIterator: the squares of the screen row by row. The original's `next`
/// says false on the very last square after giving it, and the caller drops that square.
struct RectangleIterator {
    cur: (i32, i32),
    start: (i32, i32),
    row_len: i32,
    alt_row: bool,
    cur_row: i32,
    row_index: i32,
    max_rows: i32,
}

impl RectangleIterator {
    /// zombie.iso.weather.fog.ImprovedFog.RectangleIterator.reset
    fn new(rows: i32, row_len: i32) -> Self {
        RectangleIterator {
            cur: (0, 0),
            start: (0, 0),
            row_len: (row_len as f32 / 2.0).ceil() as i32,
            alt_row: false,
            cur_row: 0,
            row_index: 0,
            max_rows: rows,
        }
    }

    /// zombie.iso.weather.fog.ImprovedFog.RectangleIterator.next
    fn next(&mut self) -> Option<(i32, i32)> {
        if self.row_len <= 0 || self.max_rows <= 0 || self.cur_row >= self.max_rows {
            return None;
        }
        let at = self.cur;
        self.row_index += 1;
        if self.row_index == self.row_len {
            self.row_len += if self.alt_row { -1 } else { 1 };
            self.row_index = 0;
            if self.alt_row {
                self.start.0 += 1;
            } else {
                self.start.1 += 1;
            }
            self.alt_row = !self.alt_row;
            self.cur = self.start;
            self.cur_row += 1;
            (self.cur_row != self.max_rows).then_some(at)
        } else {
            self.cur.0 += 1;
            self.cur.1 -= 1;
            Some(at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A building in the middle of a row cuts its fog in two and gets none itself; without fog there is nothing.
    #[test]
    fn fog_stays_out_of_buildings() {
        let cam = FogCamera {
            off_x: 0.0,
            off_y: 6400.0,
            offscreen_width: 1280,
            offscreen_height: 720,
        };
        let player = FogPlayer {
            in_vehicle: false,
            in_a_room: true,
            storm: false,
        };
        let depth = |_: f32, _: f32, _: i32| 0.5;
        let mut fog = ImprovedFog::default();
        assert!(fog
            .rectangles(&cam, 0, &player, |_, _, _| false, depth)
            .is_empty());
        fog.init(0.5);
        let open = fog.rectangles(&cam, 0, &player, |_, _, _| false, depth);
        let house = |x: i32, y: i32, _: i32| x == 106 && y == 104;
        let cut = fog.rectangles(&cam, 0, &player, house, depth);
        assert!(open.iter().all(|q| q.z == 0));
        assert_eq!(cut.len(), open.len() + 1);
        // the ground of the house: its tile's centre, from the row's rectangle up
        let (cx, _) = cam.to_screen_exact((106, 104), 0);
        let row_y = cam.to_screen_exact((106, 104), 0).1 - 160.0;
        assert!(!cut
            .iter()
            .any(|q| q.rect[1] == row_y && q.rect[0] + 64.0 <= cx && cx <= q.rect[2] - 64.0));
    }
}
