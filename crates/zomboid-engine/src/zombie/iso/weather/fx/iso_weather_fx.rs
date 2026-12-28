//! zombie.iso.weather.fx.IsoWeatherFX with its particles (WeatherParticle, CloudParticle, FogParticle, SnowParticle,
//! RainParticle), ParticleRectangle and what WeatherParticleDrawer is given: the clouds, the fog of the lowest fog
//! quality, the snow and the rain in front of the world. The statics the original reads (GameTime, the camera, the
//! options, the sandbox) are arguments; the GL side is the caller's: `render*` return the quads in the order drawn.
//! NOT PORTED: the debug bounds and `Reset`.
use super::stepped_update_float::SteppedUpdateFloat;
use crate::java::{math_max_f32, math_min_f32, JavaRandom};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// The place of each rectangle in `particleRectangles` (IsoWeatherFX.cloudId, fogId, snowId, rainId after `init`).
pub const CLOUD_ID: usize = 0;
pub const FOG_ID: usize = 1;
pub const SNOW_ID: usize = 2;
pub const RAIN_ID: usize = 3;

const WIND_SPEED_MAX: f32 = 6.0;
const FADE_TIME: f32 = 80.0;

/// The textures `init` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FxTexture {
    /// media/textures/weather/clouds_`i`.png, 0..6
    Cloud(u8),
    /// media/textures/weather/fog_`i`.png, 0..6
    Fog(u8),
    /// media/textures/weather/snow_`i + 1`.png, 0..3
    Snow(u8),
    /// media/textures/weather/fogwhite_tex.png
    FogWhite,
    /// media/textures/weather/fogcircle_tex.png
    FogCircle,
}

/// The values of the frame that `update` reads from elsewhere.
#[derive(Clone, Copy, Debug)]
pub struct FxFrame {
    /// GameTime.getMultiplier
    pub multiplier: f32,
    /// `camCharacterSquare != null && !camCharacterSquare.has(IsoFlagType.exterior)`
    pub player_indoors: bool,
    /// WeatherFxMask.playerHasMaskToDraw
    pub has_mask_to_draw: bool,
    /// Core.getZoom of the player: offscreen pixels per screen pixel
    pub zoom: f32,
    /// Core.isZoomEnabled
    pub zoom_enabled: bool,
    /// Core.getOptionPrecipitationSpeedMultiplier
    pub precipitation_speed: f32,
}

/// IsoCamera.frameState, the fields the drawing reads.
#[derive(Clone, Copy, Debug)]
pub struct FxCamera {
    pub off_x: f32,
    pub off_y: f32,
    pub offscreen_width: i32,
    pub offscreen_height: i32,
}

/// One WeatherParticleDrawer.addParticle: the corners in offscreen pixels (top left, top right, bottom right, bottom
/// left of the texture) and the colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxQuad {
    pub texture: FxTexture,
    pub corners: [[f32; 2]; 4],
    pub color: [f32; 4],
}

/// What the particles read of IsoWeatherFX.instance.
#[derive(Clone, Copy, Debug)]
struct Wind {
    angle: f32,
    angle_clouds: f32,
    speed: f32,
    speed_fog: f32,
    intensity: f32,
    precip_intensity: f32,
    cloud_intensity: f32,
    fog_intensity: f32,
    indoors_alpha: f32,
    player_indoors: bool,
    zoom_mod: f32,
    precipitation_speed: f32,
}

/// RainParticle.RenderPoints: the corners before and after the turn.
#[derive(Clone, Copy, Debug, Default)]
struct RenderPoints {
    orig: [[f64; 2]; 4],
    at: [[f64; 2]; 4],
}

impl RenderPoints {
    /// zombie.iso.weather.fx.RainParticle.RenderPoints.setDimensions
    fn set_dimensions(&mut self, w: f32, h: f32) {
        let (x, y) = (f64::from(w / 2.0), f64::from(h / 2.0));
        self.orig = [[-x, -y], [x, -y], [x, y], [-x, y]];
        self.at = self.orig;
    }

    /// zombie.iso.weather.fx.RainParticle.RenderPoints.rotate
    fn rotate(&mut self, angle: f64) {
        let (cos, sin) = (angle.cos(), angle.sin());
        for (at, o) in self.at.iter_mut().zip(self.orig) {
            *at = [o[0] * cos - o[1] * sin, o[0] * sin + o[1] * cos];
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Cloud,
    Fog,
    Snow,
    Rain {
        points: RenderPoints,
        last_intensity: f32,
    },
}

/// zombie.iso.weather.fx.WeatherParticle and its subclasses.
#[derive(Clone, Debug)]
pub struct WeatherParticle {
    kind: Kind,
    texture: FxTexture,
    /// `bounds`: x, y, width, height
    pub bounds: [i32; 4],
    color: [f32; 3],
    pub position: [f32; 2],
    velocity: [f32; 2],
    alpha: f32,
    speed: f32,
    alpha_fade_mod: SteppedUpdateFloat,
    pub render_alpha: f32,
    o_width: f32,
    o_height: f32,
    zoom_multi_w: f32,
    zoom_multi_h: f32,
    recalc_size_on_zoom: bool,
    last_zoom_mod: f32,
    last_angle: f32,
    angle_offset: f32,
    incarnate_alpha: f32,
    life: f32,
    tmp_angle: f32,
}

impl WeatherParticle {
    /// zombie.iso.weather.fx.WeatherParticle(Texture, int w, int h)
    fn new(kind: Kind, texture: FxTexture, w: i32, h: i32) -> Self {
        WeatherParticle {
            kind,
            texture,
            bounds: [0, 0, w, h],
            color: [1.0; 3],
            position: [0.0; 2],
            velocity: [0.0; 2],
            alpha: 1.0,
            speed: 0.0,
            alpha_fade_mod: SteppedUpdateFloat::new(0.0, 0.1, 0.0, 1.0),
            render_alpha: 0.0,
            o_width: w as f32,
            o_height: h as f32,
            zoom_multi_w: 0.0,
            zoom_multi_h: 0.0,
            recalc_size_on_zoom: false,
            last_zoom_mod: -1.0,
            last_angle: -1.0,
            angle_offset: 0.0,
            incarnate_alpha: 1.0,
            life: 0.0,
            tmp_angle: 0.0,
        }
    }

    /// zombie.iso.weather.fx.SnowParticle(Texture)
    fn snow(texture: FxTexture, size: (i32, i32)) -> Self {
        let mut p = Self::new(Kind::Snow, texture, size.0, size.1);
        p.recalc_size_on_zoom = true;
        p.zoom_multi_w = 1.0;
        p.zoom_multi_h = 1.0;
        p
    }

    /// zombie.iso.weather.fx.RainParticle(Texture, int height)
    fn rain<R: JavaRandom>(texture: FxTexture, height: i32, rand: &mut RandAbstract<R>) -> Self {
        let width = if height > 6 { rand.next_range(1, 2) } else { 1 };
        let mut points = RenderPoints::default();
        points.set_dimensions(width as f32, height as f32);
        let kind = Kind::Rain {
            points,
            last_intensity: -1.0,
        };
        let mut p = Self::new(kind, texture, width, height);
        p.recalc_size_on_zoom = true;
        p.zoom_multi_w = 0.0;
        p.zoom_multi_h = 2.0;
        p.set_life(rand);
        p
    }

    /// zombie.iso.weather.fx.RainParticle.setLife, SnowParticle.setLife
    fn set_life<R: JavaRandom>(&mut self, rand: &mut RandAbstract<R>) {
        self.life = match self.kind {
            Kind::Rain { .. } => rand.next_range(20, 60) as f32,
            _ => FADE_TIME + rand.next_range(60, 500) as f32,
        };
    }

    /// The end of a particle's life in RainParticle.update and SnowParticle.update: a new one somewhere else.
    fn age<R: JavaRandom>(&mut self, (w, h): (i32, i32), gain: f32, rand: &mut RandAbstract<R>) {
        self.life -= 1.0;
        if self.life < 0.0 {
            self.set_life(rand);
            self.incarnate_alpha = 0.0;
            self.position = [rand.next_range(0, w) as f32, rand.next_range(0, h) as f32];
        }
        if self.incarnate_alpha < 1.0 {
            self.incarnate_alpha += gain;
            if self.incarnate_alpha > 1.0 {
                self.incarnate_alpha = 1.0;
            }
        }
    }

    /// The angle of every subclass's `update`: `tmpAngle` in 0..=360, the velocity along it.
    fn turn(&mut self, angle: f32) {
        self.tmp_angle = wrap(angle);
        let radians = f64::from(self.tmp_angle).to_radians();
        self.velocity = [
            radians.cos() as f32 * self.speed,
            radians.sin() as f32 * self.speed,
        ];
    }

    /// zombie.iso.weather.fx.WeatherParticle.update(float, boolean)
    fn update_base(&mut self, delta: f32, (w, h): (i32, i32), do_bounds: bool) {
        self.alpha_fade_mod.update(delta);
        for (p, size) in self.position.iter_mut().zip([w, h]) {
            let s = size as f32;
            if *p > s {
                *p -= ((*p / s) as i32).wrapping_mul(size) as f32;
            } else if *p < 0.0 {
                *p -= (((*p - s) / s) as i32).wrapping_mul(size) as f32;
            }
        }
        if do_bounds {
            self.bounds[0] = self.position[0] as i32 - self.bounds[2] / 2;
            self.bounds[1] = self.position[1] as i32 - self.bounds[3] / 2;
        }
    }

    /// zombie.iso.weather.fx.WeatherParticle.updateZoomSize
    fn update_zoom_size(&mut self, zoom_mod: f32) -> bool {
        if !self.recalc_size_on_zoom || self.last_zoom_mod == zoom_mod {
            return false;
        }
        self.last_zoom_mod = zoom_mod;
        self.o_width = self.bounds[2] as f32;
        self.o_height = self.bounds[3] as f32;
        if self.last_zoom_mod > 0.0 {
            self.o_width *= 1.0 + zoom_mod * self.zoom_multi_w;
            self.o_height *= 1.0 + zoom_mod * self.zoom_multi_h;
        }
        true
    }

    /// `update(float)` of the subclasses.
    fn update<R: JavaRandom>(
        &mut self,
        delta: f32,
        size: (i32, i32),
        w: &Wind,
        rand: &mut RandAbstract<R>,
    ) {
        match self.kind {
            Kind::Cloud => self.update_cloud(delta, size, w),
            Kind::Fog => self.update_fog(delta, size, w),
            Kind::Snow => self.update_snow(delta, size, w, rand),
            Kind::Rain {
                points,
                last_intensity,
            } => self.update_rain(delta, size, w, rand, points, last_intensity),
        }
    }

    /// zombie.iso.weather.fx.CloudParticle.update
    fn update_cloud(&mut self, delta: f32, size: (i32, i32), w: &Wind) {
        // `lastIntensity` stays -1, which windIntensity never is: the angle is taken on every update
        self.turn(w.angle_clouds);
        self.last_angle = w.angle_clouds;
        self.position[0] += self.velocity[0] * w.speed_fog * delta;
        self.position[1] += self.velocity[1] * w.speed_fog * delta;
        self.update_base(delta, size, true);
        let alpha_mod = w.cloud_intensity * 0.3;
        self.render_alpha = self.alpha * alpha_mod * self.alpha_fade_mod.value() * w.indoors_alpha;
    }

    /// zombie.iso.weather.fx.FogParticle.update
    fn update_fog(&mut self, delta: f32, size: (i32, i32), w: &Wind) {
        self.turn(w.angle + (self.angle_offset - self.angle_offset * 1.0 * w.intensity));
        self.last_angle = w.angle;
        self.position[0] += self.velocity[0] * w.speed_fog * delta;
        self.position[1] += self.velocity[1] * w.speed_fog * delta;
        self.update_base(delta, size, true);
        let alpha_mod = w.fog_intensity;
        self.render_alpha = self.alpha * alpha_mod * self.alpha_fade_mod.value() * w.indoors_alpha;
    }

    /// zombie.iso.weather.fx.SnowParticle.update
    fn update_snow<R: JavaRandom>(
        &mut self,
        delta: f32,
        size: (i32, i32),
        w: &Wind,
        rand: &mut RandAbstract<R>,
    ) {
        self.turn(w.angle + (self.angle_offset - self.angle_offset * 0.5 * w.precip_intensity));
        self.last_angle = w.angle;
        if self.life >= FADE_TIME {
            self.position[0] += self.velocity[0] * w.speed * delta * w.precipitation_speed;
            self.position[1] += self.velocity[1] * w.speed * delta * w.precipitation_speed;
        } else {
            self.incarnate_alpha = self.life / FADE_TIME;
        }
        self.age(size, 0.05, rand);
        self.update_base(delta, size, true);
        self.update_zoom_size(w.zoom_mod);
        let alpha_mod = 1.0 - 0.2 * w.intensity;
        self.render_alpha = self.alpha
            * alpha_mod
            * self.alpha_fade_mod.value()
            * w.indoors_alpha
            * self.incarnate_alpha;
        self.render_alpha *= 0.7;
    }

    /// zombie.iso.weather.fx.RainParticle.update
    fn update_rain<R: JavaRandom>(
        &mut self,
        delta: f32,
        size: (i32, i32),
        w: &Wind,
        rand: &mut RandAbstract<R>,
        mut points: RenderPoints,
        mut last_intensity: f32,
    ) {
        let mut angle_update = false;
        if self.update_zoom_size(w.zoom_mod) {
            points.set_dimensions(self.o_width, self.o_height);
            angle_update = true;
        }
        if angle_update || self.last_angle != w.angle || last_intensity != w.precip_intensity {
            self.turn(w.angle + (self.angle_offset - self.angle_offset * 0.5 * w.precip_intensity));
            self.last_angle = w.angle;
            last_intensity = w.precip_intensity;
            angle_update = true;
        }
        let pace = 1.0 + w.speed * 0.1;
        self.position[0] += self.velocity[0] * pace * delta * w.precipitation_speed;
        self.position[1] += self.velocity[1] * pace * delta * w.precipitation_speed;
        self.age(size, 0.035, rand);
        self.update_base(delta, size, false);
        self.bounds[0] = self.position[0] as i32;
        self.bounds[1] = self.position[1] as i32;
        if angle_update {
            self.tmp_angle = wrap(self.tmp_angle + 90.0);
            points.rotate(f64::from(self.tmp_angle).to_radians());
        }
        let alpha_mod = 1.0 - 0.2 * w.intensity;
        self.render_alpha = self.alpha
            * alpha_mod
            * self.alpha_fade_mod.value()
            * w.indoors_alpha
            * self.incarnate_alpha;
        self.render_alpha *= 0.55;
        if w.player_indoors {
            self.render_alpha *= 0.5;
        }
        self.kind = Kind::Rain {
            points,
            last_intensity,
        };
    }

    /// zombie.iso.weather.fx.WeatherParticle.isOnScreen
    fn is_on_screen(&self, x: f32, y: f32, cam: &FxCamera) -> bool {
        let x1 = x + self.bounds[0] as f32;
        let y1 = y + self.bounds[1] as f32;
        let x2 = x1 + self.o_width;
        let y2 = y1 + self.o_height;
        if x1 >= cam.offscreen_width as f32 || x2 <= 0.0 {
            false
        } else {
            y1 < cam.offscreen_height as f32 && y2 > 0.0
        }
    }

    /// zombie.iso.weather.fx.WeatherParticle.render, RainParticle.render
    fn render(&self, off_x: f32, off_y: f32) -> FxQuad {
        let corners = if let Kind::Rain { points, .. } = &self.kind {
            let x = f64::from(off_x + self.bounds[0] as f32);
            let y = f64::from(off_y + self.bounds[1] as f32);
            points.at.map(|p| [(x + p[0]) as f32, (y + p[1]) as f32])
        } else {
            let x = off_x + self.bounds[0] as f32;
            let y = off_y + self.bounds[1] as f32;
            let (x2, y2) = (x + self.o_width, y + self.o_height);
            [[x, y], [x2, y], [x2, y2], [x, y2]]
        };
        let [r, g, b] = self.color;
        FxQuad {
            texture: self.texture,
            corners,
            color: [r, g, b, self.render_alpha],
        }
    }
}

fn wrap(mut angle: f32) -> f32 {
    if angle > 360.0 {
        angle -= 360.0;
    }
    if angle < 0.0 {
        angle += 360.0;
    }
    angle
}

/// zombie.iso.weather.fx.ParticleRectangle
#[derive(Clone, Debug)]
pub struct ParticleRectangle {
    width: i32,
    height: i32,
    pub particles: Vec<WeatherParticle>,
    pub particles_to_render: i32,
    pub particles_req_upd_cnt: i32,
}

impl ParticleRectangle {
    /// zombie.iso.weather.fx.ParticleRectangle(int id, int w, int h) and SetParticles
    fn new(width: i32, height: i32, particles: Vec<WeatherParticle>) -> Self {
        ParticleRectangle {
            width,
            height,
            particles_to_render: particles.len() as i32,
            particles,
            particles_req_upd_cnt: 0,
        }
    }

    /// zombie.iso.weather.fx.ParticleRectangle.SetParticlesStrength
    fn set_particles_strength(&mut self, str: f32) {
        self.particles_to_render = (self.particles.len() as f32 * str) as i32;
    }

    /// zombie.iso.weather.fx.ParticleRectangle.requiresUpdate
    pub fn requires_update(&self) -> bool {
        self.particles_to_render > 0 || self.particles_req_upd_cnt > 0
    }

    /// zombie.iso.weather.fx.ParticleRectangle.update
    fn update<R: JavaRandom>(&mut self, delta: f32, w: &Wind, rand: &mut RandAbstract<R>) {
        self.particles_req_upd_cnt = 0;
        for (i, p) in self.particles.iter_mut().enumerate() {
            let shown = (i as i32) < self.particles_to_render;
            p.alpha_fade_mod.set_target(if shown { 1.0 } else { 0.0 });
            p.update(delta, (self.width, self.height), w, rand);
            if p.render_alpha > 0.0 {
                self.particles_req_upd_cnt += 1;
            }
        }
    }

    /// zombie.iso.weather.fx.ParticleRectangle.render: the rectangle repeated over the offscreen buffer.
    fn render(&self, cam: &FxCamera, out: &mut Vec<FxQuad>) {
        let cells_w = cam.offscreen_width / self.width + 2;
        let cells_h = cam.offscreen_height / self.height + 2;
        let grid = |off: f32, size: i32| {
            if off >= 0.0 {
                off as i32 % size
            } else {
                size - off.abs() as i32 % size
            }
        };
        let base_x = -grid(cam.off_x, self.width);
        let base_y = -grid(cam.off_y, self.height);
        for cy in -1..cells_h {
            for cx in -1..cells_w {
                let x = (base_x + cx * self.width) as f32;
                let y = (base_y + cy * self.height) as f32;
                for p in &self.particles {
                    if p.render_alpha > 0.0 && p.is_on_screen(x, y, cam) {
                        out.push(p.render(x, y));
                    }
                }
            }
        }
    }
}

/// zombie.iso.weather.fx.IsoWeatherFX
#[derive(Clone, Debug)]
pub struct IsoWeatherFx {
    /// `particleRectangles`: clouds, fog, snow, rain
    pub rectangles: [ParticleRectangle; 4],
    player_indoors: bool,
    wind_precip_intensity: SteppedUpdateFloat,
    wind_intensity: SteppedUpdateFloat,
    wind_angle_intensity: SteppedUpdateFloat,
    precipitation_intensity: SteppedUpdateFloat,
    precipitation_intensity_snow: SteppedUpdateFloat,
    precipitation_intensity_rain: SteppedUpdateFloat,
    cloud_intensity: SteppedUpdateFloat,
    fog_intensity: SteppedUpdateFloat,
    wind_angle_mod: SteppedUpdateFloat,
    precipitation_is_snow: bool,
    fog_overlay_alpha: f32,
    pub wind_speed: f32,
    pub wind_speed_fog: f32,
    pub wind_angle: f32,
    pub wind_angle_clouds: f32,
    indoors_alpha_mod: SteppedUpdateFloat,
    wind_upd_counter: f32,
}

impl IsoWeatherFx {
    /// zombie.iso.weather.fx.IsoWeatherFX() and init: the particles, drawn from the game's Rand in the original's
    /// order. `size` is Texture.getWidth/getHeight of a texture.
    pub fn new<R: JavaRandom>(
        size: impl Fn(FxTexture) -> (i32, i32),
        rand: &mut RandAbstract<R>,
    ) -> Self {
        let step = |min| SteppedUpdateFloat::new(0.0, 0.005, min, 1.0);
        let place = |p: &mut WeatherParticle, w, h, rand: &mut RandAbstract<R>| {
            let x = rand.next_range(0, w) as f32;
            p.position = [x, rand.next_range(0, h) as f32];
        };

        let mut clouds = Vec::with_capacity(16);
        for _ in 0..16 {
            let tex = FxTexture::Cloud(rand.next(6) as u8);
            let (w, h) = size(tex);
            let mut p = WeatherParticle::new(Kind::Cloud, tex, w * 8, h * 8);
            place(&mut p, 8192, 4096, rand);
            p.speed = rand.next_float(0.01, 0.1);
            p.angle_offset = 180.0 - rand.next_float(0.0, 360.0);
            p.alpha = rand.next_float(0.25, 0.75);
            clouds.push(p);
        }
        let mut fog = Vec::with_capacity(16);
        for _ in 0..16 {
            let tex = FxTexture::Fog(rand.next(6) as u8);
            let (w, h) = size(tex);
            let mut p = WeatherParticle::new(Kind::Fog, tex, w * 2, h * 2);
            place(&mut p, 2048, 1024, rand);
            p.speed = rand.next_float(0.01, 0.1);
            p.angle_offset = 180.0 - rand.next_float(0.0, 360.0);
            p.alpha = rand.next_float(0.05, 0.25);
            fog.push(p);
        }
        let mut snow = Vec::with_capacity(1024);
        for _ in 0..1024 {
            let tex = FxTexture::Snow(rand.next(3) as u8);
            let mut p = WeatherParticle::snow(tex, size(tex));
            place(&mut p, 512, 512, rand);
            p.speed = rand.next_float(1.0, 2.0);
            p.angle_offset = 15.0 - rand.next_float(0.0, 30.0);
            p.alpha = rand.next_float(0.25, 0.6);
            snow.push(p);
        }
        let mut rain = Vec::with_capacity(1024);
        for _ in 0..1024 {
            let height = rand.next_range(5, 12);
            let mut p = WeatherParticle::rain(FxTexture::FogWhite, height, rand);
            place(&mut p, 512, 512, rand);
            p.speed = rand.next_range(7, 12) as f32;
            p.angle_offset = 3.0 - rand.next_float(0.0, 6.0);
            p.alpha = rand.next_float(0.5, 0.8);
            let r = rand.next_float(0.75, 0.8);
            let g = rand.next_float(0.85, 0.9);
            p.color = [r, g, rand.next_float(0.95, 1.0)];
            rain.push(p);
        }
        IsoWeatherFx {
            rectangles: [
                ParticleRectangle::new(8192, 4096, clouds),
                ParticleRectangle::new(2048, 1024, fog),
                ParticleRectangle::new(512, 512, snow),
                ParticleRectangle::new(512, 512, rain),
            ],
            player_indoors: false,
            wind_precip_intensity: SteppedUpdateFloat::new(0.0, 0.025, 0.0, 1.0),
            wind_intensity: step(0.0),
            wind_angle_intensity: step(-1.0),
            precipitation_intensity: step(0.0),
            precipitation_intensity_snow: step(0.0),
            precipitation_intensity_rain: step(0.0),
            cloud_intensity: step(0.0),
            fog_intensity: step(0.0),
            wind_angle_mod: step(0.0),
            precipitation_is_snow: true,
            fog_overlay_alpha: 0.0,
            wind_speed: 0.0,
            wind_speed_fog: 0.0,
            wind_angle: 90.0,
            wind_angle_clouds: 90.0,
            indoors_alpha_mod: SteppedUpdateFloat::new(1.0, 0.05, 0.0, 1.0),
            wind_upd_counter: 0.0,
        }
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.update
    pub fn update<R: JavaRandom>(&mut self, f: &FxFrame, rand: &mut RandAbstract<R>) {
        self.player_indoors = f.player_indoors;
        let delta = f.multiplier;
        if !f.has_mask_to_draw {
            if self.player_indoors && self.indoors_alpha_mod.value() > 0.0 {
                self.indoors_alpha_mod
                    .set_target(self.indoors_alpha_mod.value() - 0.05 * delta);
            } else if !self.player_indoors && self.indoors_alpha_mod.value() < 1.0 {
                self.indoors_alpha_mod
                    .set_target(self.indoors_alpha_mod.value() + 0.05 * delta);
            }
        } else {
            self.indoors_alpha_mod.set_target(1.0);
        }
        self.indoors_alpha_mod.update(delta);
        self.cloud_intensity.update(delta);
        self.wind_intensity.update(delta);
        self.wind_precip_intensity.update(delta);
        self.wind_angle_intensity.update(delta);
        self.precipitation_intensity.update(delta);
        self.fog_intensity.update(delta);
        let target = self.precipitation_intensity.get_target();
        let (snow, rain, angle_mod) = if self.precipitation_is_snow {
            (target, 0.0, 0.3)
        } else {
            (0.0, target, 0.6)
        };
        self.precipitation_intensity_snow.set_target(snow);
        self.precipitation_intensity_rain.set_target(rain);
        self.wind_angle_mod.set_target(angle_mod);
        self.precipitation_intensity_snow.update(delta);
        self.precipitation_intensity_rain.update(delta);
        self.wind_angle_mod.update(delta);
        let fog = self.fog_intensity.value() * self.indoors_alpha_mod.value();
        self.fog_overlay_alpha = 0.8 * fog;
        self.wind_upd_counter += 1.0;
        if self.wind_upd_counter > 15.0 {
            self.wind_upd_counter = 0.0;
            self.update_wind();
        }

        let modifier = 1.0 - (f.zoom - 0.5) * 0.5 * 0.75;
        let mut zoom_mod = 0.0;
        if f.zoom_enabled && f.zoom > 1.0 {
            // ClimateManager.clamp(0, 1, v)
            zoom_mod = math_max_f32(0.0, math_min_f32(1.0, (f.zoom - 1.0) * 0.6666667));
        }
        let on = |v: f32| if v <= 0.0 { 0.0 } else { 1.0 };
        let strengths = [
            on(self.cloud_intensity.value()),
            on(self.fog_intensity.value()),
            self.precipitation_intensity_snow.value() * modifier,
            self.precipitation_intensity_rain.value() * modifier,
        ];
        let wind = Wind {
            angle: self.wind_angle,
            angle_clouds: self.wind_angle_clouds,
            speed: self.wind_speed,
            speed_fog: self.wind_speed_fog,
            intensity: self.wind_intensity.value(),
            precip_intensity: self.wind_precip_intensity.value(),
            cloud_intensity: self.cloud_intensity.value(),
            fog_intensity: self.fog_intensity.value(),
            indoors_alpha: self.indoors_alpha_mod.value(),
            player_indoors: self.player_indoors,
            zoom_mod,
            precipitation_speed: f.precipitation_speed,
        };
        for (r, s) in self.rectangles.iter_mut().zip(strengths) {
            r.set_particles_strength(s);
        }
        for r in &mut self.rectangles {
            if r.requires_update() {
                r.update(delta, &wind, rand);
            }
        }
    }

    /// The block of IsoWeatherFX.update that runs on every 16th update: the wind's angles and speeds.
    fn update_wind(&mut self) {
        let angle = self.wind_angle_intensity.value();
        let precip = self.wind_precip_intensity.value();
        if angle > 0.0 {
            self.wind_angle = lerp(precip, 90.0, 0.0 + 54.0 * self.wind_angle_mod.value());
            self.wind_angle_clouds = if angle < 0.5 {
                lerp(angle * 2.0, 90.0, 0.0)
            } else {
                lerp((angle - 0.5) * 2.0, 360.0, 270.0)
            };
        } else if angle < 0.0 {
            self.wind_angle = lerp(
                precip.abs(),
                90.0,
                180.0 - 54.0 * self.wind_angle_mod.value(),
            );
            self.wind_angle_clouds = lerp(angle.abs(), 90.0, 270.0);
        } else {
            self.wind_angle = 90.0;
        }
        self.wind_speed = WIND_SPEED_MAX * precip;
        self.wind_speed_fog =
            WIND_SPEED_MAX * self.wind_intensity.value() * (4.0 + 16.0 * angle.abs());
        if self.wind_speed < 1.0 {
            self.wind_speed = 1.0;
        }
        if self.wind_speed_fog < 1.0 {
            self.wind_speed_fog = 1.0;
        }
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setWindAngleIntensity
    pub fn set_wind_angle_intensity(&mut self, intensity: f32) {
        self.wind_angle_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setWindPrecipIntensity
    pub fn set_wind_precip_intensity(&mut self, intensity: f32) {
        self.wind_precip_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setWindIntensity
    pub fn set_wind_intensity(&mut self, intensity: f32) {
        self.wind_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setFogIntensity, `max_fog`: SandboxOptions.maxFogIntensity
    pub fn set_fog_intensity(&mut self, mut intensity: f32, max_fog: i32) {
        match max_fog {
            2 => intensity = math_min_f32(intensity, 0.75),
            3 => intensity = math_min_f32(intensity, 0.5),
            4 => intensity = math_min_f32(intensity, 0.0),
            _ => {}
        }
        self.fog_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setCloudIntensity
    pub fn set_cloud_intensity(&mut self, intensity: f32) {
        self.cloud_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setPrecipitationIntensity, `max_rain_fx`: SandboxOptions.maxRainFxIntensity
    pub fn set_precipitation_intensity(&mut self, mut intensity: f32, max_rain_fx: i32) {
        match max_rain_fx {
            2 => intensity *= 0.75,
            3 => intensity *= 0.5,
            _ => {}
        }
        if intensity > 0.0 {
            intensity = 0.05 + 0.95 * intensity;
        }
        self.precipitation_intensity.set_target(intensity);
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.setPrecipitationIsSnow
    pub fn set_precipitation_is_snow(&mut self, snow: bool) {
        self.precipitation_is_snow = snow;
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.hasCloudsToRender
    pub fn has_clouds_to_render(&self) -> bool {
        self.cloud_intensity.value() > 0.0 || self.rectangles[CLOUD_ID].requires_update()
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.hasPrecipitationToRender
    pub fn has_precipitation_to_render(&self) -> bool {
        self.precipitation_intensity.value() > 0.0
            || self.rectangles[SNOW_ID].requires_update()
            || self.rectangles[RAIN_ID].requires_update()
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.hasFogToRender
    pub fn has_fog_to_render(&self) -> bool {
        self.fog_intensity.value() > 0.0 || self.rectangles[FOG_ID].requires_update()
    }

    /// The layers a frame draws, in order. Without a mask IsoWeatherFX.render (fog only at fog quality 2, the
    /// precipitation unless option 3); with one the layers of WeatherFxMask.renderFxMask (the precipitation only
    /// with option 1), each through the mask.
    pub fn layers(&self, masked: bool, fog_quality: i32, render_precipitation: i32) -> Vec<usize> {
        let mut out = Vec::new();
        let most = if masked { 1 } else { 2 };
        if !masked || self.has_clouds_to_render() {
            out.push(CLOUD_ID);
        }
        if fog_quality == 2 && (!masked || self.has_fog_to_render()) {
            out.push(FOG_ID);
        }
        if render_precipitation <= most && (!masked || self.has_precipitation_to_render()) {
            out.push(SNOW_ID);
            out.push(RAIN_ID);
        }
        out
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.renderClouds, renderFog (without the circle), renderPrecipitation: the
    /// quads of one rectangle, as WeatherParticleDrawer.render draws them: texture by texture, in the order the
    /// textures were first used.
    pub fn render(&self, id: usize, cam: &FxCamera) -> Vec<FxQuad> {
        let mut quads = Vec::new();
        if self.rectangles[id].requires_update() {
            self.rectangles[id].render(cam, &mut quads);
        }
        let mut order: Vec<FxTexture> = Vec::new();
        for q in &quads {
            if !order.contains(&q.texture) {
                order.push(q.texture);
            }
        }
        quads.sort_by_key(|q| order.iter().position(|t| *t == q.texture));
        quads
    }

    /// zombie.iso.weather.fx.IsoWeatherFX.renderFogCircle: the clear circle around the player and the white around it,
    /// in SCREEN pixels. `zoom`: Core.getCurrentPlayerZoom, `right_click`: IsoCamera.getRightClickOffX/Y.
    pub fn render_fog_circle(
        &self,
        screen: (i32, i32),
        zoom: f32,
        right_click: (f32, f32),
    ) -> Vec<FxQuad> {
        if self.fog_overlay_alpha <= 0.0 {
            return Vec::new();
        }
        let (sw, sh) = screen;
        let mut cw = 2048 - (512.0 * self.fog_intensity.value()) as i32;
        let mut ch = 1024 - (256.0 * self.fog_intensity.value()) as i32;
        cw = (cw as f32 / zoom) as i32;
        ch = (ch as f32 / zoom) as i32;
        let mut cx = sw / 2 - cw / 2;
        let mut cy = sh / 2 - ch / 2;
        cx = (cx as f32 - right_click.0 / zoom) as i32;
        cy = (cy as f32 - right_click.1 / zoom) as i32;
        let (ex, ey) = (cx + cw, cy + ch);
        [
            (FxTexture::FogCircle, cx, cy, cw, ch),
            (FxTexture::FogWhite, 0, 0, cx, sh),
            (FxTexture::FogWhite, cx, 0, cw, cy),
            (FxTexture::FogWhite, ex, 0, sw - ex, sh),
            (FxTexture::FogWhite, cx, ey, cw, sh - ey),
        ]
        .map(|(texture, x, y, w, h)| {
            let (x, y, x2, y2) = (x as f32, y as f32, (x + w) as f32, (y + h) as f32);
            FxQuad {
                texture,
                corners: [[x, y], [x2, y], [x2, y2], [x, y2]],
                color: [1.0, 1.0, 1.0, self.fog_overlay_alpha],
            }
        })
        .to_vec()
    }
}

/// zombie.iso.weather.fx.IsoWeatherFX.lerp
fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;

    fn fx(rand: &mut RandAbstract<Random>) -> IsoWeatherFx {
        IsoWeatherFx::new(|_| (64, 64), rand)
    }

    fn frame(indoors: bool) -> FxFrame {
        FxFrame {
            multiplier: 1.6,
            player_indoors: indoors,
            has_mask_to_draw: false,
            zoom: 1.0,
            zoom_enabled: true,
            precipitation_speed: 1.0,
        }
    }

    const CAMERA: FxCamera = FxCamera {
        off_x: -1000.0,
        off_y: 700.0,
        offscreen_width: 1920,
        offscreen_height: 1080,
    };

    /// Dry weather draws nothing; rain comes in, only as rain, and is gone again after it stopped or under a roof.
    #[test]
    fn rain_comes_and_goes() {
        let mut rand = RandAbstract::new(Random::new(7));
        let mut fx = fx(&mut rand);
        for _ in 0..30 {
            fx.update(&frame(false), &mut rand);
        }
        assert!((0..4).all(|id| fx.render(id, &CAMERA).is_empty()));
        fx.set_precipitation_is_snow(false);
        fx.set_precipitation_intensity(1.0, 1);
        for _ in 0..200 {
            fx.update(&frame(false), &mut rand);
        }
        let wet = fx.render(RAIN_ID, &CAMERA).len();
        assert!(wet > 1000, "{wet} drops");
        assert!(fx.render(SNOW_ID, &CAMERA).is_empty());
        let mut inside = fx.clone();
        for _ in 0..200 {
            inside.update(&frame(true), &mut rand);
        }
        assert!(inside.render(RAIN_ID, &CAMERA).is_empty());
        fx.set_precipitation_intensity(0.0, 1);
        for _ in 0..200 {
            fx.update(&frame(false), &mut rand);
        }
        assert!(fx.render(RAIN_ID, &CAMERA).is_empty());
    }
}
