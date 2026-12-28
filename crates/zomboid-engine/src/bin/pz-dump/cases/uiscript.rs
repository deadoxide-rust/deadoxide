//! pz-dump textentry, printmedia, newgame, charcreate: UiScriptProbe on the port, over the same script file.

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring;
use zomboid_engine::se::krka::kahlua::vm::kahlua_util::tostring;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::core::color::color_to_abgr;
use zomboid_engine::zombie::core::opengl::vbo_renderer::{Run, RunShader};
use zomboid_engine::zombie::core::sprite_renderer::GenericSpriteRenderState;
use zomboid_engine::zombie::core::textures::texture_draw::Type;
use zomboid_engine::zombie::input::game_keyboard::KeyEvent;
use zomboid_engine::zombie::lua::lua_manager::LuaManager;
use zomboid_engine::zombie::lua::{exposed_ui, text_entry, ui_input};
use zomboid_engine::zombie::ui::ui_font::UIFont;

use crate::common::{luaload_after, MenuFrame};

/// One `lua` line: the chunk's results, or its error
fn lua(lm: &mut LuaManager, code: &str) -> Result<String, String> {
    let src: Vec<u16> = code.encode_utf16().collect();
    let files = lm.platform.compile_files.borrow().clone();
    let f = loadstring(&src, Some("script"), lm.env.clone(), &files)
        .map_err(|e| format!("{code}: {e:?}"))?;
    let r = lm
        .thread
        .pcall_args(&Object::Closure(f), &[])
        .map_err(|e| format!("{code}: {e:?}"))?;
    let values = match r.first() {
        Some(Object::Boolean(true)) => &r[1..],
        _ => &r[..r.len().min(2)],
    };
    let mut line = String::from("LUA");
    for v in values {
        let v = tostring(v, Some(&mut lm.thread)).map_err(|e| format!("{e:?}"))?;
        let _ = write!(line, " {}", String::from_utf16_lossy(&v));
    }
    Ok(line + "\n")
}

fn hex(sb: &mut String, values: impl IntoIterator<Item = f32>) {
    for v in values {
        let _ = write!(sb, " {:x}", v.to_bits());
    }
}

fn glyphs(sb: &mut String, run: &Run) {
    for quad in run.vertices.chunks(4) {
        sb.push_str("GLYPH");
        hex(sb, quad.iter().flat_map(|v| v.xy));
        let c = quad[0].rgba;
        let _ = writeln!(sb, " {:x}", color_to_abgr(c[0], c[1], c[2], c[3]));
    }
}

/// UiScriptProbe.dump: MenuDrawProbe's lines without their numbers and unused fields, and a text's run as TEXT and GLYPH lines
fn dump(sb: &mut String, list: &str, s: &GenericSpriteRenderState) {
    for (d, style) in s.sprite[..s.num_sprites].iter().zip(&s.style) {
        // one run for each page of the font
        for (i, run) in d.drawer.iter().flat_map(|runs| runs.iter().enumerate()) {
            if let RunShader::Sdf {
                threshold,
                shadow,
                outline_thick,
                outline_color,
            } = run.shader
            {
                if i == 0 {
                    let _ = write!(sb, "TEXT {list}");
                    hex(sb, [threshold, shadow, outline_thick]);
                    hex(sb, outline_color);
                    sb.push('\n');
                }
            }
            glyphs(sb, run);
        }
        if d.drawer.is_some() {
            continue;
        }
        let tex = d.tex.as_ref().filter(|_| d.r#type == Type::GlDraw);
        let name = tex.map(|t| t.borrow().name.clone());
        let name = name.unwrap_or_else(|| "-".into());
        let _ = write!(sb, "DRAW {list} {} {name}", d.r#type.name());
        let mut ints = vec![d.col0, d.col1, d.col2, d.col3];
        if d.r#type == Type::GlDraw {
            hex(sb, [d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3]);
            hex(sb, [d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2, d.v3]);
        } else {
            ints = vec![d.a, d.b, d.c, d.d];
            match d.r#type {
                Type::GlEnable | Type::GlDisable | Type::GlClear | Type::GlStencilMask => {
                    ints.truncate(1);
                }
                Type::GlAlphaFunc => {
                    hex(sb, [d.f1]);
                    ints.truncate(1);
                }
                Type::GlStencilFunc | Type::GlStencilOp => ints.truncate(3),
                Type::GlColorMask => {
                    hex(sb, [d.x0]);
                    ints.truncate(3);
                }
                _ => {}
            }
        }
        for c in ints {
            let _ = write!(sb, " {c:x}");
        }
        let _ = writeln!(sb, " {}", style.name());
    }
}

pub fn play(lm: &mut LuaManager, script: &str) -> Result<String, String> {
    // AtomUI's glyphs have their images from the start in the original; here the renderer's thread makes them. The
    // other fonts' stay as without a window: no image, a plain quad
    let root = lm.statics.state.client.borrow().clone();
    let root = root.map(|c| c.textures.borrow().root().to_path_buf());
    let root = root.ok_or("no client")?;
    exposed_ui::with_tm(&lm.statics, |tm| {
        use UIFont::*;
        for font in [
            SdfRegular,
            SdfBold,
            SdfItalic,
            SdfBoldItalic,
            SdfOldRegular,
            SdfOldBold,
            SdfOldItalic,
            SdfOldBoldItalic,
            SdfRobertoSans,
            SdfCaveat,
        ] {
            if let Some(f) = tm.get_font_from_enum(Some(font)) {
                f.borrow_mut().init_char_images(&root);
            }
        }
    })
    .map_err(|e| format!("{e:?}"))?;
    let env = lm.env.clone();
    let mut sb = String::new();
    let mut held: Vec<usize> = Vec::new();
    let mut now: i64 = 1_800_000_000_000;
    let mut frame = 0;
    for line in script.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(code) = line.strip_prefix("lua ") {
            sb += &lua(lm, code)?;
            continue;
        }
        let bad = |e| format!("{line}: {e}");
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 6 || p[0] != "frame" {
            return Err(format!("bad script line: {line}"));
        }
        let n: Vec<i32> = p[1..6]
            .iter()
            .map(|t| t.parse::<i32>().map_err(bad))
            .collect::<Result<_, _>>()?;
        let mut events = Vec::new();
        for e in &p[6..] {
            let (kind, what) = e.split_at(1);
            if kind == "=" {
                let text = what.replace('_', " ");
                events.extend(text.encode_utf16().map(|character| KeyEvent {
                    key: 0,
                    down: true,
                    character,
                }));
                continue;
            }
            let key: usize = what.parse().map_err(bad)?;
            held.retain(|k| *k != key);
            if kind != "-" {
                held.push(key);
            }
            events.push(KeyEvent {
                key: key as i32,
                down: kind != "-",
                character: 0,
            });
        }
        lm.platform.current_time_millis.set(now);
        let statics = lm.statics.clone();
        let mut down = [false; 8];
        down[0] = n[2] != 0;
        {
            let mut mouse = statics.state.mouse.borrow_mut();
            mouse.set(n[0], n[1], down, now);
            mouse.wheel_delta = n[3];
        }
        {
            let mut keyboard = statics.state.keyboard.borrow_mut();
            keyboard.set_state(&held);
            keyboard.events = events;
        }
        let failed = |e| format!("{line}: {e:?}");
        ui_input::game_keyboard_update(&statics, &env, &mut lm.thread).map_err(failed)?;
        ui_input::ui_manager_update(&statics, &env, &mut lm.thread, true).map_err(failed)?;
        statics.state.sprite_renderer.borrow_mut().pre_populating();
        exposed_ui::ui_manager_render(&statics, &env, &mut lm.thread).map_err(failed)?;
        text_entry::update_keyboard(&statics, &env, &mut lm.thread).map_err(failed)?;
        let sr = statics.state.sprite_renderer.borrow();
        let (ui, main) = (&sr.populating.state_ui, &sr.populating.main);
        let _ = writeln!(sb, "FRAME {frame}");
        if n[4] != 0 {
            dump(&mut sb, "ui", ui);
            dump(&mut sb, "main", main);
        }
        frame += 1;
        now += 1100;
    }
    Ok(sb)
}

fn uiscript(root: &Path, cache_dir: &str, script: &str, dirs: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::game_window::ClientStartup;
    let text = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
    let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
    luaload_after(
        root,
        cache_dir,
        dirs,
        true,
        Some(std::rc::Rc::new(startup)),
        Some(MenuFrame::Script(Box::leak(text.into_boxed_str()))),
    )
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("textentry" | "printmedia" | "newgame" | "charcreate") if a.len() >= 5 => {
            uiscript(Path::new(&a[2]), &a[3], &a[4], &a[5..])
        }
        _ => return None,
    })
}
