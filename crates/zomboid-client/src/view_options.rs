//! The options screen's zoom, vertical sync and frame rate, as the menu session has them now, for the world's window.
use std::sync::Mutex;
use std::time::{Duration, Instant};
use zomboid_engine::zombie::core::core::KeyMaps;
use zomboid_engine::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2;
use zomboid_engine::zombie::iso::player_camera::PlayerCamera;

#[derive(Clone)]
pub struct ViewOptions {
    /// `Core.getOptionBloodDecals`: 0, none, to 10, all
    pub blood_decals: i32,
    /// `getOptionZoom`, `getOptionZoomLevels2x`, `getAutoZoom(0)`
    pub zoom: bool,
    pub zoom_levels: String,
    pub auto_zoom: bool,
    /// `getOptionPanCameraWhileAiming`
    pub pan_while_aiming: bool,
    /// `getOptionPanCameraWhileDriving`
    pub pan_while_driving: bool,
    /// `isToggleToAim`, `isToggleToRun`, `isToggleToSprint`, `isOptiondblTapJogToSprint`
    pub toggle_to_aim: bool,
    pub toggle_to_run: bool,
    pub toggle_to_sprint: bool,
    pub double_tap_to_sprint: bool,
    pub keys: KeyMaps,
    pub vsync: bool,
    /// `PerformanceSettings.getLockFPS`, `isFramerateUncapped`
    pub lock_fps: i32,
    pub uncapped: bool,
    /// Core.getOptionDoWindSpriteEffects
    pub wind_sprites: bool,
    /// Core.getOptionDoDoorSpriteEffects
    pub door_sprites: bool,
    pub weather: crate::weather_renderer::WeatherOptions,
}

static NOW: Mutex<Option<ViewOptions>> = Mutex::new(None);

pub fn set(o: ViewOptions) {
    if let Ok(mut g) = NOW.lock() {
        *g = Some(o);
    }
}

type View = (MultiTextureFbo2, PlayerCamera);
static VIEW: Mutex<Option<View>> = Mutex::new(None);

/// The zoom and the camera of the frame just drawn, for the session's scripts.
pub fn set_view(zoom: MultiTextureFbo2, camera: PlayerCamera) {
    if let Ok(mut g) = VIEW.lock() {
        *g = Some((zoom, camera));
    }
}

pub fn take_view() -> Option<View> {
    VIEW.lock().ok().and_then(|mut g| g.take())
}

/// None without a menu session (a world opened straight from the command line).
pub fn get() -> Option<ViewOptions> {
    NOW.lock().ok().and_then(|g| g.clone())
}

impl ViewOptions {
    /// Whether frames must not wait for the display. A limit the display can show is kept synchronized without vertical
    /// sync too: the same frames, without a torn picture.
    pub fn unsynchronized(&self, refresh_hz: f32) -> bool {
        !self.vsync && (self.uncapped || self.lock_fps as f32 > refresh_hz + 1.0)
    }

    /// The time between two frames that the display does not already give.
    pub fn period(&self, refresh_hz: f32) -> Option<Duration> {
        let limited = !self.uncapped
            && self.lock_fps > 0
            && (self.unsynchronized(refresh_hz) || (self.lock_fps as f32) < refresh_hz - 1.0);
        limited.then(|| Duration::from_nanos(1_000_000_000 / self.lock_fps as u64))
    }
}

/// The keys of a world opened without a menu session: the game's defaults, with the arrows too.
pub fn default_keys() -> KeyMaps {
    let mut m = KeyMaps::default();
    for (name, key, alt) in [
        ("Forward", 17, 200),
        ("Backward", 31, 208),
        ("Left", 30, 203),
        ("Right", 32, 205),
        ("Run", 42, 54),
        ("Sprint", 56, 184),
        ("Crouch", 46, 0),
        ("Melee", 57, 0),
        ("Interact", 18, 0),
        ("Aim", 29, 10001),
    ] {
        m.add_key_binding(Some(name), key, alt, false, false, false);
    }
    m
}

/// zombie.GameWindow.mainThreadStep's accumulator: a frame each `period`, the time a late one lost is not made up.
#[derive(Default)]
pub struct Pacer {
    next: Option<Instant>,
}

impl Pacer {
    /// How long to wait from `now` before the next frame.
    pub fn wait(&mut self, period: Option<Duration>, now: Instant) -> Duration {
        let Some(period) = period else {
            self.next = None;
            return Duration::ZERO;
        };
        let due = self.next.unwrap_or(now);
        let late = now.saturating_duration_since(due);
        // `accumulator %= desiredDt`
        let rest = Duration::from_nanos((late.as_nanos() % period.as_nanos()) as u64);
        let start = if late.is_zero() { due } else { now - rest };
        self.next = Some(start + period);
        due.saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(vsync: bool, lock_fps: i32, uncapped: bool) -> ViewOptions {
        ViewOptions {
            blood_decals: 10,
            zoom: true,
            zoom_levels: String::new(),
            auto_zoom: false,
            pan_while_aiming: true,
            pan_while_driving: false,
            toggle_to_aim: false,
            toggle_to_run: false,
            toggle_to_sprint: false,
            double_tap_to_sprint: false,
            keys: KeyMaps::default(),
            vsync,
            lock_fps,
            uncapped,
            wind_sprites: false,
            door_sprites: true,
            weather: Default::default(),
        }
    }

    #[test]
    fn the_display_or_the_limit_paces_the_frames() {
        let ms = |o: ViewOptions| {
            (
                o.unsynchronized(60.0),
                o.period(60.0).map(|p| p.as_millis()),
            )
        };
        assert_eq!(ms(options(false, 60, false)), (false, None));
        assert_eq!(ms(options(false, 30, false)), (false, Some(33)));
        assert_eq!(ms(options(true, 30, false)), (false, Some(33)));
        assert_eq!(ms(options(false, 120, false)), (true, Some(8)));
        assert_eq!(ms(options(false, 60, true)), (true, None));
        assert_eq!(ms(options(true, 60, true)), (false, None));
    }

    #[test]
    fn a_late_frame_does_not_bring_a_burst() {
        let ms = Duration::from_millis;
        let (mut p, t) = (Pacer::default(), Instant::now());
        assert_eq!(p.wait(Some(ms(10)), t), ms(0));
        assert_eq!(p.wait(Some(ms(10)), t + ms(4)), ms(6));
        // due at 20, drawn at 45: the next ones are due at 50 and 60
        assert_eq!(p.wait(Some(ms(10)), t + ms(45)), ms(0));
        assert_eq!(p.wait(Some(ms(10)), t + ms(46)), ms(4));
        assert_eq!(p.wait(Some(ms(10)), t + ms(52)), ms(8));
    }
}
