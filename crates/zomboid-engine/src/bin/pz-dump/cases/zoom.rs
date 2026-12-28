//! pz-dump zoom: ZoomProbe on the port (zombie::core::textures::multi_texture_fbo2).
use std::fmt::Write;
use zomboid_engine::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2;

const OPTIONS: [&str; 9] = [
    "",
    ";;",
    "50;100;150;200",
    "200;50",
    "75",
    "25;250;25;33;x;100",
    "150;;125",
    "-100;+75",
    "999",
];
const WHEEL: [i32; 20] = [
    1, 1, 1, 1, 1, 1, 1, -1, -1, -1, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1,
];

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1).map(String::as_str) == Some("zoom")).then(|| {
        let f = |v: f32| format!("{:x}", v.to_bits());
        let mut out = String::new();
        for fps in [0.25f32, 1.0, 3.0] {
            // GameTime.getMultiplier over getTrueMultiplier with every other factor 1
            let ratio = fps * 0.8;
            for option in OPTIONS {
                let mut z = MultiTextureFbo2::default();
                z.set_zoom_levels_from_option(option);
                let (min, max) = (f(z.min_zoom()), f(z.max_zoom()));
                let _ = writeln!(out, "option '{option}' {} min {min} max {max}", f(ratio));
                for del in WHEEL {
                    z.do_zoom_scroll(del);
                    let _ = write!(out, "wheel {del} {}", f(z.target_zoom()));
                    for _ in 0..7 {
                        z.update(None, ratio);
                        let _ = write!(out, " {}", f(z.zoom()));
                    }
                    out.push('\n');
                }
                z.zoom_enabled = false;
                z.do_zoom_scroll(1);
                z.update(None, ratio);
                let (t, z0) = (f(z.target_zoom()), f(z.zoom()));
                let _ = writeln!(out, "off {t} {z0} {} {}", f(z.min_zoom()), f(z.max_zoom()));
            }
        }
        Ok(out)
    })
}
