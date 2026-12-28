//! pz-dump tislogo: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// `pz-dump tislogo <game>`: TISLogoProbe's runs over zombie::game_states::tis_logo_state (enter, then update per
/// frame; one input on one frame), printed in its format.
pub fn tislogo() -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::game_states::game_state_machine::StateAction;
    use zomboid_engine::zombie::game_states::tis_logo_state::TISLogoState;
    // fpsMultiplier, the frame of the input (-1: none), the input (0 left, else the key): TISLogoProbe.RUNS
    let runs: [(f32, i32, usize); 8] = [
        (1.0, -1, 0),
        (2.37, -1, 0),
        (0.5, -1, 0),
        (1.0, 30, 0),
        (1.0, 200, 57),
        (2.37, 5, 1),
        (1.0, 120, 28),
        (1.0, 0, 0),
    ];
    let mut out = String::new();
    for (r, &(fps, at, input)) in runs.iter().enumerate() {
        let gt = zomboid_engine::zombie::game_time::GameTime {
            fps_multiplier: fps,
            ..Default::default()
        };
        let mut s = TISLogoState::default();
        s.enter(&mut false);
        for fr in 0..600 {
            let hit = fr == at;
            let act = s.update(&gt, hit && input == 0, |k| hit && input != 0 && k == input);
            let _ = writeln!(
                out,
                "{r} {fr} {} {} {} {:x} {:x} {:x} {}",
                act.name(),
                s.stage,
                s.screen_number,
                s.alpha.to_bits(),
                s.target_alpha.to_bits(),
                s.logo_display_time.to_bits(),
                s.no_render
            );
            if act == StateAction::Continue {
                break;
            }
        }
    }
    tislogo_draw(&mut out);
    Ok(out)
}

/// TISLogoProbe's draw section: the constructor's LogoElements (without the files), enter, render over the scripted
/// frames and exit.
fn tislogo_draw(out: &mut String) {
    use std::cell::RefCell;
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::zombie::core::sprite_renderer::SpriteRenderer;
    use zomboid_engine::zombie::core::textures::texture::{PngSize, Texture, TextureRef};
    use zomboid_engine::zombie::core::textures::texture_draw::Type;
    use zomboid_engine::zombie::game_states::tis_logo_state::{
        LogoElement, LogoFrame, TISLogoState, LOGOS,
    };
    const SCREENS: [(i32, i32); 6] = [
        (1280, 720),
        (1920, 1080),
        (800, 600),
        (3840, 2160),
        (1000, 1500),
        (1367, 769),
    ];
    const FRAMES: [(i32, f32, bool); 6] = [
        (1, 0.5, false),
        (1, 1.0, false),
        (2, 0.37, false),
        (2, 1.0, false),
        (2, 0.0, false),
        (2, 0.8, true),
    ];
    const SIZES: [(i32, i32); 5] = [(1024, 421), (512, 188), (600, 600), (333, 1000), (7, 3)];
    let elements = |out: &mut String, s: &TISLogoState| {
        for (n, e) in [
            ("logoTis", &s.logo_tis),
            ("logoFmod", &s.logo_fmod),
            ("logoGa", &s.logo_ga),
            ("logoAr", &s.logo_ar),
            ("logoVb", &s.logo_vb),
        ] {
            let _ = writeln!(
                out,
                "ELEM {n} {} {} {} {} {}",
                e.texture.is_some(),
                e.x,
                e.y,
                e.width,
                e.height
            );
        }
    };
    let root = Path::new(".");
    let mut png = PngSize::default();
    for k in 0..SCREENS.len() * 2 {
        let (screen_w, screen_h) = SCREENS[k % SCREENS.len()];
        let _ = writeln!(out, "DRAW {screen_w} {screen_h} {k}");
        let mut made: Vec<(usize, TextureRef)> = Vec::new();
        let [tis, fmod, ga, ar, vb] = std::array::from_fn(|i| {
            let (width, height) = SIZES[(i + k) % SIZES.len()];
            let kind = if k < SCREENS.len() {
                0
            } else if i == k % 5 {
                1
            } else if i == (k + 2) % 5 {
                2
            } else {
                0
            };
            let _ = writeln!(out, "NEW {}", LOGOS[i]);
            let texture = (kind != 2).then(|| {
                let t: TextureRef = Rc::new(RefCell::new(Texture {
                    name: i.to_string(),
                    width,
                    height,
                    split_x: 0,
                    split_y: 0,
                    split_w: 0,
                    split_h: 0,
                    offset_x: 0,
                    offset_y: 0,
                    width_orig: 0,
                    height_orig: 0,
                    data_path: String::new(),
                    ready: kind == 0,
                    x_start: 0.0,
                    y_start: 0.0,
                    x_end: 0.0,
                    y_end: 0.0,
                    width_hw: 0,
                    height_hw: 0,
                }));
                made.push((i, t.clone()));
                t
            });
            LogoElement::from_texture(texture, root, &mut png)
        });
        let mut s = TISLogoState {
            logo_tis: tis,
            logo_fmod: fmod,
            logo_ga: ga,
            logo_ar: ar,
            logo_vb: vb,
            ..Default::default()
        };
        elements(out, &s);
        let mut suspend = false;
        s.enter(&mut suspend);
        let _ = writeln!(out, "ENTER {suspend}");
        for (screen, alpha, no_render) in FRAMES {
            s.screen_number = screen;
            s.alpha = alpha;
            s.no_render = no_render;
            let _ = writeln!(out, "FRAME {screen} {:x} {no_render}", alpha.to_bits());
            let mut sr = SpriteRenderer::default();
            // the text and the quads in call order: the FMOD line is drawn right after its logo, the last quad
            let mut text = String::new();
            let mut centre = |_: &mut SpriteRenderer, x: f64, y: f64, line: &str, a: f32| {
                let _ = writeln!(
                    text,
                    "TEXT {:x} {:x} {:x} {line}",
                    x.to_bits(),
                    y.to_bits(),
                    f64::from(a).to_bits()
                );
            };
            s.render(&mut LogoFrame {
                sr: &mut sr,
                draw_string_centre: &mut centre,
                screen_w,
                screen_h,
                root,
                png: &mut png,
            });
            let q = &sr.populating.main;
            for d in q.sprite[..q.num_sprites]
                .iter()
                .filter(|d| d.r#type == Type::GlDraw)
            {
                let name = d.tex.as_ref().map_or("null".to_string(), |t| {
                    made.iter()
                        .find(|(_, m)| Rc::ptr_eq(m, t))
                        .map_or("?".to_string(), |(i, _)| i.to_string())
                });
                let _ = writeln!(
                    out,
                    "QUAD {name} {:x} {:x} {:x} {:x} {:x}",
                    d.x0.to_bits(),
                    d.y0.to_bits(),
                    d.x2.to_bits(),
                    d.y2.to_bits(),
                    d.col0
                );
            }
            out.push_str(&text);
            elements(out, &s);
        }
        s.exit(&mut suspend);
        let _ = writeln!(out, "EXIT {suspend}");
    }
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("tislogo") if a.len() == 3 => tislogo(),
        _ => return None,
    })
}
