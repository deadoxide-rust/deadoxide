//! pz-dump msrender: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// msrender (MsRenderProbe.java): Credit's constructor, preloadBackgroundTextures' calls, NinePatchTexture.setImageData
/// over the real media/ui/NinePatch*.png, renderNinePatchTextures/renderNinePatchTexture at fixed clocks, renderVideo's
/// decision and letterbox, and render's reloading-Lua box and fadeAlpha quad, in the probe's format.
pub fn msrender(root: &Path) -> Result<String, String> {
    use std::cell::RefCell;
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::zombie::core::textures::image_data::ImageData;
    use zomboid_engine::zombie::core::textures::nine_patch_texture::NinePatchTexture;
    use zomboid_engine::zombie::core::textures::texture::{Texture, TextureRef};
    use zomboid_engine::zombie::game_states::main_screen_state as mss;
    let b = |f: f32| format!("{:x}", f.to_bits());
    let d = |v: f64| format!("{:x}", v.to_bits());
    let tex = |name: &str| -> TextureRef {
        Rc::new(RefCell::new(Texture {
            name: name.to_string(),
            width: 0,
            height: 0,
            split_x: 0,
            split_y: 0,
            split_w: 0,
            split_h: 0,
            offset_x: 0,
            offset_y: 0,
            width_orig: 0,
            height_orig: 0,
            data_path: String::new(),
            ready: true,
            x_start: 0.0,
            y_start: 0.0,
            x_end: 0.0,
            y_end: 0.0,
            width_hw: 0,
            height_hw: 0,
        }))
    };
    let mut out = String::new();
    let (ta, tb) = (tex("A"), tex("B"));
    let tname = |t: &Option<TextureRef>| match t {
        None => "null",
        Some(t) if Rc::ptr_eq(t, &ta) => "A",
        Some(t) if Rc::ptr_eq(t, &tb) => "B",
        Some(_) => "?",
    };
    for (t, n) in [(None, None), (Some(ta.clone()), Some(tb.clone()))] {
        let c = mss::Credit::new(t, n);
        let _ = writeln!(
            out,
            "CREDIT {} {} {} {} {} {} {} {}",
            tname(&c.title),
            tname(&c.name),
            c.disappear_delay,
            b(c.name_alpha),
            b(c.name_appear_delay),
            b(c.name_target_alpha),
            b(c.title_alpha),
            b(c.title_target_alpha)
        );
    }
    for comp in [false, true] {
        for call in mss::preload_background_textures_plan(comp) {
            let _ = match call {
                mss::PreloadCall::SharedFlags(p, f) => {
                    writeln!(out, "PRELOAD {comp} getSharedTexture {p} {f}")
                }
                mss::PreloadCall::Shared(p) => writeln!(out, "PRELOAD {comp} getSharedTexture {p}"),
                mss::PreloadCall::Animated(p) => {
                    writeln!(out, "PRELOAD {comp} AnimatedTextures.getTexture {p}")
                }
            };
        }
    }
    let mut shared: std::collections::HashMap<String, NinePatchTexture> = Default::default();
    for p in mss::NINE_PATCH_TEXTURES {
        let bytes = std::fs::read(root.join(p)).map_err(|e| format!("{p}: {e}"))?;
        let img = ImageData::from_png(&bytes).map_err(|e| format!("{p}: {e}"))?;
        let mut npt = NinePatchTexture::new(p);
        npt.ready = true;
        npt.set_image_data(&img);
        let _ = write!(out, "NINEPATCH {p}");
        for v in npt.widths {
            let _ = write!(out, " {v}");
        }
        out.push_str(" |");
        for v in npt.heights {
            let _ = write!(out, " {v}");
        }
        let _ = writeln!(out, " min {} {}", npt.get_min_width(), npt.get_min_height());
        shared.insert(p.to_string(), npt);
    }
    shared.insert(
        "media/ui/NotReady.png".into(),
        NinePatchTexture::new("media/ui/NotReady.png"),
    );
    let rec = RefCell::new(String::new());
    let mut render = |n: &NinePatchTexture, x: f32, y: f32, w: f32, h: f32| {
        let _ = writeln!(
            rec.borrow_mut(),
            "render {} {} {} {} {}",
            n.path,
            b(x),
            b(y),
            b(w),
            b(h)
        );
    };
    let clocks: [i64; 12] = [
        0,
        1,
        750,
        1178,
        2356,
        4712,
        9425,
        123456789,
        1700000000000,
        1765000000000,
        1765432109876,
        9007199254740993,
    ];
    for ms in clocks {
        let mut get = |p: &str| shared.get(p);
        mss::MainScreenState::render_nine_patch_textures(ms, &mut get, &mut render);
        let _ = writeln!(out, "NPTS {ms}");
        out.push_str(&rec.borrow());
        rec.borrow_mut().clear();
    }
    let paths = [
        "media/ui/Missing.png",
        "media/ui/NotReady.png",
        "media/ui/NinePatch3.png",
        "media/ui/NinePatch1.png",
    ];
    for p in paths {
        for (x, y) in [(3.25f32, -7.5f32), (-100.0, 0.0), (1.0e7, 2.0)] {
            for ms in [2356i64, 1765432109876] {
                let ret = mss::MainScreenState::render_nine_patch_texture(
                    shared.get(p),
                    x,
                    y,
                    ms,
                    &mut render,
                );
                let _ = writeln!(out, "NPT {p} {} {} {ms} -> {}", b(x), b(y), b(ret));
                out.push_str(&rec.borrow());
                rec.borrow_mut().clear();
            }
        }
    }
    let sizes: [(i32, i32); 18] = [
        (1920, 1080),
        (1280, 720),
        (1366, 768),
        (2560, 1080),
        (1024, 768),
        (800, 600),
        (3840, 2160),
        (1600, 900),
        (2560, 1600),
        (1280, 1024),
        (7, 1000),
        (1000, 7),
        (1, 1),
        (0, 0),
        (1921, 1081),
        (3440, 1440),
        (5120, 1440),
        (1080, 1920),
    ];
    for (w, h) in sizes {
        for (name, state) in [
            ("null", mss::VideoState::Null),
            ("invalid", mss::VideoState::Invalid),
            ("valid", mss::VideoState::Valid),
        ] {
            let plan = mss::render_video_plan(state, w, h);
            let _ = writeln!(out, "VIDEO {w} {h} {name}");
            if let Some(v) = plan {
                let one = b(1.0);
                let _ = writeln!(
                    out,
                    "RenderFrame video\nrenderi video {} {} {} {} {one} {one} {one} {}",
                    v.x,
                    v.y,
                    v.width,
                    v.height,
                    b(v.alpha)
                );
            }
        }
    }
    let rgba = mss::RELOADING_LUA_BOX_RGBA;
    for (w, h) in [(1920, 1080), (1366, 768), (801, 599)] {
        for (measure, line) in [(75, 15), (80, 19), (0, 0), (121, 24)] {
            for reloading in [false, true] {
                for fade in [0.0f32, 0.004, 0.37, 1.0, -0.5] {
                    let _ = writeln!(
                        out,
                        "RENDER {w} {h} {measure} {line} {reloading} {}",
                        b(fade)
                    );
                    if reloading {
                        let bx = mss::reloading_lua_box(w, measure, line);
                        let one = d(1.0);
                        let _ = writeln!(
                            out,
                            "MeasureStringX Small {}\nrenderi null {} {} {} {} {} {} {} {}\nDrawStringCentre {} {} {} {one} {one} {one} {one}",
                            mss::RELOADING_LUA_TEXT,
                            bx.x,
                            bx.y,
                            bx.width,
                            bx.height,
                            b(rgba[0]),
                            b(rgba[1]),
                            b(rgba[2]),
                            b(rgba[3]),
                            d(bx.text_x),
                            d(bx.text_y),
                            mss::RELOADING_LUA_TEXT
                        );
                    }
                    let s = mss::MainScreenState {
                        fade_alpha: fade,
                        ..Default::default()
                    };
                    if let Some([x, y, fw, fh, a]) = s.fade_overlay_args(w, h) {
                        let _ = writeln!(
                            out,
                            "DrawTexture black {} {} {} {} {}",
                            d(x),
                            d(y),
                            d(fw),
                            d(fh),
                            d(a)
                        );
                    }
                }
            }
        }
    }
    // NinePatchTexture.render over the four files, nearest and linear
    use zomboid_engine::zombie::core::sprite_renderer::SpriteRenderer;
    let rects: [[f32; 4]; 5] = [
        [10.0, 10.0, 200.0, 200.0],
        [3.25, -7.5, 137.5, 61.25],
        [0.0, 0.0, 64.0, 64.0],
        [1.0, 1.0, 2.0, 2.0],
        [5.0, 5.0, 33.3, 500.0],
    ];
    let colours = [
        [1.0f32, 1.0, 1.0, 1.0],
        [0.25, 0.5, 0.75, 0.5],
        [1.0, 1.0, 1.0, 0.0],
    ];
    for (i, p) in mss::NINE_PATCH_TEXTURES.into_iter().enumerate() {
        let npt = &shared[p];
        for filter in [9728, 9729] {
            for [x, y, w, h] in rects {
                for c in colours {
                    let mut sr = SpriteRenderer::default();
                    npt.render(&mut sr, None, filter == 9729, x, y, w, h, c);
                    let state = sr.populating.get_active_state();
                    let _ = writeln!(
                        out,
                        "NPRENDER {} {filter} {} {} {} {}",
                        i + 1,
                        b(w),
                        b(h),
                        b(c[3]),
                        state.num_sprites
                    );
                    for t in &state.sprite[..state.num_sprites] {
                        for v in [
                            t.x0, t.x1, t.x2, t.x3, t.y0, t.y1, t.y2, t.y3, t.u0, t.u1, t.u2, t.u3,
                            t.v0, t.v1, t.v2, t.v3,
                        ] {
                            let _ = write!(out, "{} ", b(v));
                        }
                        let _ = writeln!(out, "{:x}", t.col0);
                    }
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("msrender") if a.len() == 4 => msrender(Path::new(&a[2])),
        _ => return None,
    })
}
