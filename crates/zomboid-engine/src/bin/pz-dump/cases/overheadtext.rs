//! pz-dump overheadtext: OverheadTextProbe on the port (zombie::ui::text_draw_object, zombie::chat::chat_element,
//! zombie::ui::action_progress_bar).
use std::fmt::Write;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::zombie::chat::chat_element::{ChatElement, LineSettings};
use zomboid_engine::zombie::chat::nine_grid_texture::NineGridTexture;
use zomboid_engine::zombie::core::sprite_renderer::{GenericSpriteRenderState, SpriteRenderer};
use zomboid_engine::zombie::core::textures::texture::TextureRef;
use zomboid_engine::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use zomboid_engine::zombie::lua::exposed_methods::core_size;
use zomboid_engine::zombie::lua::exposed_ui::with_tm;
use zomboid_engine::zombie::lua::exposer::JavaStatics;
use zomboid_engine::zombie::lua::overhead_text::render_bar;
use zomboid_engine::zombie::ui::action_progress_bar::ActionProgressBar;
use zomboid_engine::zombie::ui::text_draw_object::{SharedTexture, TextDrawObject};
use zomboid_engine::zombie::ui::text_manager::TextManager;
use zomboid_engine::zombie::ui::ui_font::UIFont;

use crate::common::{luaload_after, MenuFrame};

const PICTURES: [&str; 14] = [
    "NineGridBlack_topleft",
    "NineGridBlack_topmid",
    "NineGridBlack_topright",
    "NineGridBlack_left",
    "NineGridBlack_mid",
    "NineGridBlack_right",
    "NineGridBlack_botleft",
    "NineGridBlack_botmid",
    "NineGridBlack_botright",
    "BuildBar_Bkg",
    "BuildBar_Bar",
    "Icon_music_notes",
    "Item_Axe",
    "Item_Hammer",
];
const TEXTS: [&str; 15] = [
    "Hello",
    "",
    "+1 Strength",
    "one two  three",
    "[col=255,0,0]red[/] plain [col=0,128,255]blue",
    "[br/]first[br/]second[br/][br/]last",
    "note [img=music] here",
    "[img=Axe] and [img=Hammer,10,200,30]",
    "[img=nothing_like_it]x",
    "[fnt=Large]big[/] small",
    "[cdt=2]timed",
    "a[b]c [col=1,2]bad [unknown=5] [",
    "Acentua\u{e7}\u{e3}o e \u{20ac}",
    "A long sentence that is cut in more than one line because the player keeps talking about the weather, the food and the zombies outside",
    "Averyveryverylongwordwithoutanyspacethatmustbecutbythemaximumnumberofcharactersofaline_and_then_some_more",
];

struct Out {
    sb: String,
    statics: Rc<JavaStatics>,
    screen: (i32, i32),
    backdrop: NineGridTexture,
}

pub(super) fn draws(sb: &mut String, s: &GenericSpriteRenderState, from: usize) {
    for d in &s.sprite[from..s.num_sprites] {
        if d.r#type.name() != "glDraw" {
            continue;
        }
        let name = d.tex.as_ref().map_or("-".to_string(), |t| t.borrow().name.clone());
        let _ = write!(sb, "DRAW {name}");
        for f in [
            d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1, d.v2,
            d.v3,
        ] {
            let _ = write!(sb, " {:x}", f.to_bits());
        }
        for c in [d.col0, d.col1, d.col2, d.col3] {
            let _ = write!(sb, " {c:x}");
        }
        sb.push('\n');
    }
}

impl Out {
    fn draw(&mut self, f: impl FnOnce(&mut SpriteRenderer, (i32, i32), &NineGridTexture)) {
        let mut sr = self.statics.state.sprite_renderer.borrow_mut();
        let (ui, main) = (sr.populating.state_ui.num_sprites, sr.populating.main.num_sprites);
        f(&mut sr, self.screen, &self.backdrop);
        draws(&mut self.sb, &sr.populating.state_ui, ui);
        draws(&mut self.sb, &sr.populating.main, main);
    }

    fn sizes(&mut self, t: &TextDrawObject) {
        let _ = write!(
            self.sb,
            "SIZE {} {} {:x} \"",
            t.get_width(),
            t.get_height(),
            t.get_internal_clock().to_bits()
        );
        for c in t.get_unformatted().encode_utf16() {
            if (0x20..0x7f).contains(&c) && c != 0x22 && c != 0x5c {
                self.sb.push(c as u8 as char);
            } else {
                let _ = write!(self.sb, "\\u{c:04x}");
            }
        }
        self.sb.push_str("\"\n");
    }

    fn texts(&mut self, tm: &TextManager, texture: SharedTexture<'_>) {
        for (n, text) in TEXTS.iter().enumerate() {
            let _ = writeln!(self.sb, "HALO {n}");
            let mut note = TextDrawObject::new(255, 255, 255, true, true, true, true, true, false);
            note.set_default_font(UIFont::Small, tm, &mut *texture);
            note.set_default_colors_int(0, 255, 0, 255);
            note.set_draw_background(true);
            note.set_allow_images(true);
            note.set_allow_any_image(true);
            note.set_outline_colors(0.0, 0.0, 0.0, 0.33);
            note.read_string(Some(text), tm, &mut *texture);
            self.sizes(&note);
            let alpha = if n % 2 == 0 { 1.0 } else { 0.4 };
            self.draw(|sr, screen, bd| {
                note.draw(sr, screen, Some(bd), 421.0, 300.0, true, alpha);
            });
            let _ = writeln!(self.sb, "LINE {n}");
            let mut line = TextDrawObject::new(0, 0, 0, true, true, true, true, true, true);
            line.set_settings(n % 2 == 0, true, true, n % 3 != 0, true, n % 4 < 2);
            line.set_default_colors(0.9, 0.7, 0.5, 1.0);
            let font = if n % 2 == 0 { UIFont::Dialogue } else { UIFont::Medium };
            let max = if n % 3 == 0 { 20 } else { 75 };
            line.read_string_font(font, Some(text), max, tm, &mut *texture);
            self.sizes(&line);
            let outlines = line.get_default_font_enum() != UIFont::Dialogue;
            self.draw(|sr, screen, bd| {
                line.draw(sr, screen, Some(bd), -10.5, 90.25, outlines, 1.0);
            });
        }
    }

    fn chat(&mut self, tm: &TextManager, texture: SharedTexture<'_>) {
        let mut chat = ChatElement::new(5, tm, &mut *texture);
        let set = LineSettings {
            bbcode: true,
            images: true,
            icons: true,
            colors: true,
            fonts: true,
            equalize_heights: false,
        };
        for step in 0..40 {
            if step % 6 == 0 && step < 30 {
                let text = TEXTS[(step / 6 * 4 + 2) % TEXTS.len()];
                let font = if step % 12 == 0 { UIFont::Dialogue } else { UIFont::Medium };
                chat.add_chat_line(text, [0.6, 0.7, 0.9], font, "default", set, tm, &mut *texture);
            }
            chat.update(MULTIPLIER);
            let _ = writeln!(self.sb, "CHAT {step} {} {}", chat.speaking, chat.has_chat_to_display);
            if step % 3 == 0 {
                self.draw(|sr, screen, bd| {
                    if chat.render_batched(640, 360, false) {
                        chat.render(sr, screen, Some(bd));
                    }
                });
            }
        }
    }

    fn bar(&mut self, bg: &(TextureRef, i32, i32), fg: &(TextureRef, i32, i32)) {
        const I: f32 = f32::INFINITY;
        let values = [1.0, 0.0, 0.25, 0.5, 0.999, 1.0, 1.0, 1.0, I, I, I, 1.0, 1.0, 1.0];
        for size in 1..=4 {
            let mut bar = ActionProgressBar::new(0, 0, bg.1, bg.2);
            bar.set_value(1.0);
            bar.element.visible = false;
            for (i, v) in values.into_iter().enumerate() {
                if v == I {
                    bar.animation_progress = 0.3 * (i as i32 - 7) as f32;
                }
                bar.set_value(v);
                let x = 10800.25 + i as f32 * 0.37;
                let (y, z) = (9700.5, (i % 3) as f32);
                // GameTime.getRealworldSecondsSinceLastUpdate at fpsMultiplier 1
                bar.update(0.016_666_668, true, |b| {
                    let at = (x_to_screen(x, y, 2), y_to_screen(x, y, z, 0, 2));
                    let camera = (69000.75_f32 as i32 as f32, 655600.5_f32 as i32 as f32);
                    b.update_screen_pos(Some(at), (bg.1, bg.2), size as f32, camera, (0.0, 0.0), 1.0, 0);
                });
                let _ = writeln!(
                    self.sb,
                    "BAR {size} {i} {} {} {} {}",
                    bar.element.visible,
                    bar.delay_hide,
                    zomboid_engine::java::double_to_string(bar.element.x),
                    zomboid_engine::java::double_to_string(bar.element.y)
                );
                self.draw(|sr, _, _| render_bar(&bar, bg, fg, size as f32, true, sr));
            }
        }
    }
}

/// GameTime.getMultiplier of the probe: 1 * 1 * 1 * 1 * 0.8
const MULTIPLIER: f32 = 0.8;

/// OverheadTextProbe's output, over the menu's startup
pub fn dump(statics: &Rc<JavaStatics>) -> Result<String, String> {
    let client = statics.state.client.borrow().clone().ok_or("no client startup")?;
    let mut texture = |name: &str| {
        let mut textures = client.textures.borrow_mut();
        let t = textures.get_shared_texture(&client.fs, Some(name))?;
        let root = textures.root().to_path_buf();
        let (w, h) = {
            let mut tb = t.borrow_mut();
            (
                tb.get_width(&root, &mut textures.png_size),
                tb.get_height(&root, &mut textures.png_size),
            )
        };
        Some((t, w, h))
    };
    let mut sb = String::new();
    for p in PICTURES {
        if texture(p).is_none() {
            let _ = writeln!(sb, "NO PICTURE {p}");
        }
    }
    client.textures.borrow_mut().finish_loading();
    let _ = writeln!(sb, "MULTIPLIER {:x}", MULTIPLIER.to_bits());
    let backdrop = NineGridTexture::new("NineGridBlack", 5, |n| texture(n).map(|t| t.0));
    let mut out = Out {
        sb,
        statics: statics.clone(),
        screen: core_size(statics),
        backdrop,
    };
    let bg = texture("BuildBar_Bkg").ok_or("BuildBar_Bkg")?;
    let fg = texture("BuildBar_Bar").ok_or("BuildBar_Bar")?;
    with_tm(statics, |tm| {
        out.texts(tm, &mut texture);
        out.chat(tm, &mut texture);
    })
    .map_err(|e| format!("{e:?}"))?;
    out.bar(&bg, &fg);
    Ok(out.sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("overheadtext") if a.len() >= 4 => {
            use zomboid_engine::zombie::game_window::ClientStartup;
            let root = Path::new(&a[2]);
            match ClientStartup::init(root) {
                Ok(startup) => luaload_after(
                    root,
                    &a[3],
                    &a[4..],
                    true,
                    Some(Rc::new(startup)),
                    Some(MenuFrame::Dump(dump)),
                ),
                Err(e) => Err(format!("startup: {e}")),
            }
        }
        _ => return None,
    })
}
