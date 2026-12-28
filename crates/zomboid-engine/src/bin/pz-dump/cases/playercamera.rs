//! pz-dump playercamera: PlayerCameraProbe on the port (zombie::iso::player_camera).
use std::fmt::Write;
use zomboid_engine::zombie::iso::player_camera::{Pan, PlayerCamera};

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1).map(String::as_str) == Some("playercamera")).then(|| {
        let f = |v: f32| format!("{:x}", v.to_bits());
        let mut out = String::new();
        for screen in [(1920, 1050), (1366, 768), (800, 1201)] {
            for zoom in [1.0f32, 0.25, 1.1, 2.5] {
                for (mode, held) in [(0, Pan::None), (1, Pan::Key), (2, Pan::Aim)] {
                    let mut c = PlayerCamera::default();
                    let (mut x, mut y, mut z) = (8303.53f32, 11689.21f32, 0.0f32);
                    let (mut n, mut now) = (0, 0);
                    for mouse in [(960, 525), (1900, 20), (5, 600), (700, 760)] {
                        let pan = if n < 21 { held } else { Pan::None };
                        for ms in [16, 7, 33, 0, 100, 9, 700] {
                            now += if n == 0 { 0 } else { ms };
                            c.update((x, y, z), screen, zoom, mouse, pan, now);
                            let (sx, sy) = (333.7f32 * zoom, 90.2f32 * zoom);
                            let _ = writeln!(
                                out,
                                "{} {} {mode} {n} off {} {} {} {} pan {} {} iso {} {} screen {} {}",
                                screen.0,
                                f(zoom),
                                f(c.off_x),
                                f(c.off_y),
                                f(c.get_off_x()),
                                f(c.get_off_y()),
                                f(c.right_click_x),
                                f(c.right_click_y),
                                f(c.x_to_iso(sx, sy, 1.0)),
                                f(c.y_to_iso(sx, sy, 1.0)),
                                f(c.iso_to_screen_x(8300.25, 11690.5)),
                                f(c.iso_to_screen_y(8300.25, 11690.5, 1.0)),
                            );
                            x += 0.137;
                            y -= 0.061;
                            z += 0.04;
                            n += 1;
                        }
                    }
                }
            }
        }
        Ok(out)
    })
}
