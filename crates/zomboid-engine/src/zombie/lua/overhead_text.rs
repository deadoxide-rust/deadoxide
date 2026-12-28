//! What is drawn over the player's head: the halo note (zombie.characters.HaloTextHelper.update,
//! IsoGameCharacter.setHaloNote), the spoken lines (IsoGameCharacter.Say, SayShout, SayWhisper) and the bar of the timed
//! action (UIManager.ProgressBar), with the Lua methods that make them. IsoGameCharacter.updateTextObjects steps them and
//! IsoGameCharacter.renderlast places them; IngameState.renderframetext draws them.
//!
//! NOT PORTED: DoSneezeText and doSleepSpeech, the car key over a player beside their car (`userName` is only drawn for
//! it in single player) and `Say`'s profanity filter (off outside the tutorial). SayRadio is radio_devices.rs's.
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_methods::{
    core_size, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_str, string_arg, want_args,
};
use super::exposed_player::IsoPlayerObject;
use super::exposed_ui::{ui_manager, with_tm};
use super::exposer::{Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use super::timed_action::character_arg;
use crate::java;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::chat::chat_element::{ChatElement, LineSettings};
use crate::zombie::chat::chat_manager::ChatBase;
use crate::zombie::chat::nine_grid_texture::NineGridTexture;
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::iso::fbo_render_chunk::fbo_render_levels::{x_to_screen, y_to_screen};
use crate::zombie::ui::action_progress_bar::ActionProgressBar;
use crate::zombie::ui::text_draw_object::{SharedTexture, TextDrawObject};
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;

/// `UIManager.ProgressBar[0]` with its two pictures and their sizes
pub struct ProgressBar {
    pub bar: ActionProgressBar,
    background: (TextureRef, i32, i32),
    foreground: (TextureRef, i32, i32),
}

/// The text fields of IsoPlayer.players[0] and the batches of TextDrawObject and ChatElement
pub struct Overhead {
    /// IsoPlayer.username
    pub username: String,
    /// IsoGameCharacter.chatElement (made by the first line; the original's constructor makes it)
    pub chat: Option<ChatElement>,
    /// IsoGameCharacter.haloNote: null until the first updateTextObjects (initTextObjects)
    pub halo_note: Option<TextDrawObject>,
    /// IsoGameCharacter.haloDispTime
    halo_disp_time: f32,
    pub last_spoken_line: Option<String>,
    /// ChatElement.backdropTexture
    pub(super) backdrop: Option<Rc<NineGridTexture>>,
    /// The halo note's TextDrawObject.RenderBatch: x, y, alpha
    halo_batch: Option<(i32, i32, f32)>,
    /// `chatElement` is in ChatElement.renderBatch
    chat_batched: bool,
    pub progress_bar: Option<ProgressBar>,
}

impl Default for Overhead {
    fn default() -> Self {
        Overhead {
            username: "Bob".into(),
            chat: None,
            halo_note: None,
            halo_disp_time: 128.0,
            last_spoken_line: None,
            backdrop: None,
            halo_batch: None,
            chat_batched: false,
            progress_bar: None,
        }
    }
}

/// Runs `f` with the overhead state, TextManager.instance and Texture.getSharedTexture; None without a client's startup.
pub(super) fn with_overhead<T>(
    s: &Rc<JavaStatics>,
    f: impl FnOnce(&mut Overhead, &TextManager, SharedTexture<'_>) -> T,
) -> Option<T> {
    let client = s.state.client.borrow().clone()?;
    let mut shared = |name: &str| {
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
    with_tm(s, |tm| {
        f(&mut s.state.overhead.borrow_mut(), tm, &mut shared)
    })
    .ok()
}

/// zombie.characters.IsoGameCharacter.chatElement, with the 5 lines initTextObjects gives a player
pub(super) fn chat<'a>(
    o: &'a mut Overhead,
    tm: &TextManager,
    texture: SharedTexture<'_>,
) -> &'a mut ChatElement {
    if o.backdrop.is_none() {
        let grid = NineGridTexture::new("NineGridBlack", 5, |n| texture(n).map(|t| t.0));
        o.backdrop = Some(Rc::new(grid));
    }
    o.chat
        .get_or_insert_with(|| ChatElement::new(5, tm, texture))
}

/// zombie.characters.IsoGameCharacter.setHaloNote(String, int, int, int, float)
pub(super) fn set_halo_note(
    s: &Rc<JavaStatics>,
    str: Option<&str>,
    [r, g, b]: [i32; 3],
    disp_time: Option<f32>,
) {
    with_overhead(s, |o, tm, texture| {
        let disp_time = disp_time.unwrap_or(o.halo_disp_time);
        if let (Some(note), Some(str)) = (&mut o.halo_note, str) {
            o.halo_disp_time = disp_time;
            note.set_default_colors_int(r, g, b, 255);
            note.read_string(Some(str), tm, texture);
            note.set_internal_tick_clock(disp_time);
        }
    });
}

/// zombie.chat.defaultChats.RangeBasedChat.selectFont
fn select_font(text: &str, tm: &TextManager) -> UIFont {
    let font = tm.get_font_from_enum(Some(UIFont::Dialogue));
    let known = font.map_or(0, |f| f.borrow().chars.len());
    if text.encode_utf16().any(|c| usize::from(c) > known) {
        UIFont::Medium
    } else {
        UIFont::Dialogue
    }
}

/// zombie.chat.ChatManager.showInfoMessage(author, msg) and sendMessageToChat(author, shout, msg) of a single player:
/// RangeBasedChat.showInSpeechBubble in the player's own ChatElement, in their speech colour (Core's text colour, as
/// IsoPlayer's constructors leave it). Nothing before ChatManager.init.
fn show_in_speech_bubble(
    s: &Rc<JavaStatics>,
    base: Option<ChatBase>,
    msg: &str,
) -> Result<(), Fail> {
    let Some(base) = base else {
        return Ok(());
    };
    let text = {
        let colors = super::exposed_colors::state(s);
        let icons = s.state.chat_icons.borrow();
        icons.parse_string_for_chat_bubble(msg, &colors.colors)
    };
    let c = super::exposed_core::mp_text_color(s)?;
    let colour = [c.r.get(), c.g.get(), c.b.get()];
    let set = LineSettings {
        bbcode: base.settings.allow_bbcode,
        images: base.settings.allow_images,
        icons: base.settings.allow_chat_icons,
        colors: base.settings.allow_colors,
        fonts: base.settings.allow_fonts,
        equalize_heights: base.settings.equalize_line_heights,
    };
    let tag = base.custom_tag.unwrap_or("default");
    with_overhead(s, |o, tm, texture| {
        let font = select_font(&text, tm);
        chat(o, tm, &mut *texture).add_chat_line(&text, colour, font, tag, set, tm, texture);
    });
    Ok(())
}

/// zombie.characters.IsoGameCharacter.ProcessSay for its tags "default", "whisper" and "shout"
pub(super) fn say(s: &Rc<JavaStatics>, line: &str, tag: &str) -> Result<(), Fail> {
    let base = |shout: bool| {
        let chats = s.state.chat_manager.borrow();
        let base = if shout {
            &chats.shout_chat
        } else {
            &chats.say_chat
        };
        base.clone()
    };
    match tag {
        "default" => show_in_speech_bubble(s, base(false), line)?,
        "whisper" => {}
        "shout" => {
            let msg = java::trim(line);
            if !msg.is_empty() {
                show_in_speech_bubble(s, base(true), msg)?;
            }
        }
        // an unknown tag says nothing
        _ => return Ok(()),
    }
    s.state.overhead.borrow_mut().last_spoken_line = Some(line.to_string());
    Ok(())
}

/// zombie.ui.UIManager.trySetProgressBarValue(0, value)
pub(super) fn try_set_progress_bar_value(s: &Rc<JavaStatics>, value: f32) -> bool {
    match &mut s.state.overhead.borrow_mut().progress_bar {
        Some(b) => {
            b.bar.set_value(value);
            true
        }
        None => false,
    }
}

impl MenuSession {
    /// The `ActionProgressBar`s of zombie.ui.UIManager.init: `new ActionProgressBar(0, 0)`, value 1, hidden. Only the
    /// first player's.
    pub(super) fn init_progress_bar(&mut self) {
        with_overhead(&self.lm.statics, |o, _, texture| {
            let (Some(background), Some(foreground)) =
                (texture("BuildBar_Bkg"), texture("BuildBar_Bar"))
            else {
                return;
            };
            let mut bar = ActionProgressBar::new(0, 0, background.1, background.2);
            bar.set_value(1.0);
            bar.element.visible = false;
            o.progress_bar = Some(ProgressBar {
                bar,
                background,
                foreground,
            });
        });
    }

    /// zombie.characters.IsoPlayer.updateUsername (single player)
    pub(super) fn update_username(&mut self) {
        let Some(p) = &self.world_load.player0 else {
            return;
        };
        let p = p.player.borrow();
        if let Some(d) = &p.character.descriptor {
            self.lm.statics.state.overhead.borrow_mut().username =
                format!("{}{}", d.forename, d.surname);
        }
    }

    /// zombie.characters.IsoGameCharacter.updateTextObjects of the player, then zombie.characters.HaloTextHelper.update
    /// (IsoWorld.updateWorld).
    pub(super) fn update_overhead_text(&mut self) {
        let s = self.lm.statics.clone();
        if self.world_load.player0.is_none() {
            let mut h = s.state.halo_text.borrow_mut();
            h.queued_lines[0] = None;
            h.current_lines[0] = None;
            return;
        }
        let multiplier = self.game_multiplier();
        let timer = with_overhead(&s, |o, tm, texture| {
            chat(o, tm, &mut *texture);
            // initTextObjects
            let note = o.halo_note.get_or_insert_with(|| {
                let mut t = TextDrawObject::new(255, 255, 255, true, true, true, true, true, false);
                t.set_default_font(UIFont::Small, tm, texture);
                t.set_default_colors_int(0, 255, 0, 255);
                t.set_draw_background(true);
                t.set_allow_images(true);
                t.set_allow_any_image(true);
                t.set_outline_colors(0.0, 0.0, 0.0, 0.33);
                t
            });
            if note.get_internal_clock() > 0.0 {
                note.update_internal_tick_clock(1.25 * multiplier);
            }
            if let Some(c) = &mut o.chat {
                c.update(multiplier);
            }
            note.get_internal_clock()
        });
        let Some(timer) = timer else {
            return;
        };
        let note = {
            let mut h = s.state.halo_text.borrow_mut();
            let over = timer <= 0.2 * multiplier;
            if over {
                h.current_lines[0] = None;
            }
            let queued = if over { h.queued_lines[0].take() } else { None };
            if queued.is_some() {
                h.current_lines[0].clone_from(&queued);
            }
            queued
        };
        if let Some(note) = note {
            set_halo_note(&s, Some(&note), [0, 255, 0], None);
        }
    }

    /// The player's x, y, z with the camera's getOffX, getOffY and Core.getZoom(0)
    fn camera_view(&self) -> Option<([f32; 3], [f32; 3])> {
        let p = self.world_load.player0.as_ref()?.player.borrow();
        let m = &p.character.moving;
        let c = self.lm.statics.state.camera.borrow();
        let c = c.as_ref()?;
        Some(([m.x, m.y, m.z], [c.get_off_x(), c.get_off_y(), c.zoom]))
    }

    /// zombie.ui.ActionProgressBar.update(0)
    pub(super) fn update_progress_bar(&mut self) {
        let scale = self.core_option_int("optionActionProgressBarSize") as f32;
        let seconds = self.game_time().get_realworld_seconds_since_last_update();
        let view = self.camera_view();
        let visible_all_ui = ui_manager(&self.lm.statics).borrow().visible_all_ui;
        let mut o = self.lm.statics.state.overhead.borrow_mut();
        let Some(b) = &mut o.progress_bar else {
            return;
        };
        let size = (b.background.1, b.background.2);
        b.bar.update(seconds, visible_all_ui, |bar| {
            if let Some(([x, y, z], [off_x, off_y, zoom])) = view {
                let at = (x_to_screen(x, y, 2), y_to_screen(x, y, z, 0, 2));
                bar.update_screen_pos(Some(at), size, scale, (off_x, off_y), (0.0, 0.0), zoom, 0);
            }
        });
    }

    /// The player's part of zombie.characters.IsoGameCharacter.renderlast (IsoWorld.render): where the texts go, from
    /// getNameCoords up. `offsetX` and `offsetY` are 0 and the camera's `fixJigglyModels*` is not ported.
    pub(super) fn render_last_overhead(&mut self) {
        let Some(([x, y, z], [off_x, off_y, zoom])) = self.camera_view() else {
            return;
        };
        let s = &self.lm.statics;
        super::radio_devices::render_last(s, [off_x, off_y, zoom]);
        let ignore_radio = super::radio_devices::ignore_radio_lines(s);
        let mut o = s.state.overhead.borrow_mut();
        let sx = (x_to_screen(x, y, 2) - off_x) / zoom;
        let mut sy = (y_to_screen(x, y, z, 0, 2) - off_y - 128.0) / zoom;
        if let Some(b) = o.progress_bar.as_ref().filter(|b| b.bar.element.visible) {
            sy -= (b.bar.element.height as i32 + 2) as f32;
        }
        let disp_time = o.halo_disp_time;
        o.halo_batch = None;
        let note = o
            .halo_note
            .as_ref()
            .map(|n| (n.get_internal_clock(), n.get_height()));
        if let Some((clock, height)) = note.filter(|n| n.0 > 0.0) {
            let alp = (clock / (disp_time / 4.0)).min(1.0);
            sy -= (height + 2) as f32;
            o.halo_batch = Some((sx as i32, sy as i32, alp));
        }
        o.chat_batched = match &mut o.chat {
            Some(c) => c.render_batched(sx as i32, sy as i32, ignore_radio),
            None => false,
        };
    }

    /// zombie.ui.ActionProgressBar.isVisible
    pub(super) fn progress_bar_visible(&self) -> bool {
        let o = self.lm.statics.state.overhead.borrow();
        o.progress_bar
            .as_ref()
            .is_some_and(|b| b.bar.element.visible)
    }

    /// zombie.ui.ActionProgressBar.render, its pictures through UIElement.DrawUVSliceTexture
    pub(super) fn render_progress_bar(&mut self) {
        let s = &self.lm.statics;
        let scale = self.core_option_int("optionActionProgressBarSize") as f32;
        let visible_all_ui = ui_manager(s).borrow().visible_all_ui;
        if let Some(b) = &s.state.overhead.borrow().progress_bar {
            let mut sr = s.state.sprite_renderer.borrow_mut();
            render_bar(
                &b.bar,
                &b.background,
                &b.foreground,
                scale,
                visible_all_ui,
                &mut sr,
            );
        }
    }

    /// zombie.ui.TextDrawObject.RenderBatch(0)
    pub(super) fn render_halo_batch(&mut self) {
        let s = &self.lm.statics;
        let mut o = s.state.overhead.borrow_mut();
        let Some((x, y, alpha)) = o.halo_batch.take() else {
            return;
        };
        if let Some(note) = &o.halo_note {
            note.draw(
                &mut s.state.sprite_renderer.borrow_mut(),
                core_size(s),
                o.backdrop.as_deref(),
                f64::from(x),
                f64::from(y),
                true,
                alpha,
            );
        }
    }

    /// zombie.chat.ChatElement.RenderBatch(0)
    pub(super) fn render_chat_batch(&mut self) {
        let s = &self.lm.statics;
        let o = &mut *s.state.overhead.borrow_mut();
        super::radio_devices::render_batch(
            s,
            &mut s.state.sprite_renderer.borrow_mut(),
            core_size(s),
            o.backdrop.as_deref(),
        );
        if !std::mem::take(&mut o.chat_batched) {
            return;
        }
        if let Some(c) = &mut o.chat {
            let sr = &mut s.state.sprite_renderer.borrow_mut();
            c.render(sr, core_size(s), o.backdrop.as_deref());
        }
    }
}

/// zombie.ui.ActionProgressBar.render with its two pictures and their sizes
pub fn render_bar(
    bar: &ActionProgressBar,
    bg: &(TextureRef, i32, i32),
    fg: &(TextureRef, i32, i32),
    scale: f32,
    visible_all_ui: bool,
    sr: &mut SpriteRenderer,
) {
    let fg_offset_y = fg.0.borrow().offset_y as f32;
    // getAbsoluteX/Y of an element without a parent
    let at = (
        f64::from(bar.element.x as i32),
        f64::from(bar.element.y as i32),
    );
    let sr = std::cell::RefCell::new(sr);
    bar.render(
        visible_all_ui,
        scale,
        (bg.1, bg.2),
        (fg.1, fg.2, fg_offset_y),
        |a, b, c, d| sr.borrow_mut().indie_gl_blend_func_separate(a, b, c, d),
        |front, x, y, w, h, start, end| {
            let tex = if front { &fg.0 } else { &bg.0 };
            let ([x, y, w, h], uv) = uv_slice(tex, at, [x, y, w, h], start, end);
            let mut sr = sr.borrow_mut();
            let state = sr.populating.get_active_state();
            state.render_uv(Some(tex), x, y, w, h, 1.0, 1.0, 1.0, 1.0, uv);
        },
    );
}

/// zombie.ui.UIElement.DrawUVSliceTexture over the texture's whole height: the quad and the UVs of its four corners.
fn uv_slice(
    tex: &TextureRef,
    (abs_x, abs_y): (f64, f64),
    [x, y, width, height]: [f32; 4],
    x_start: f32,
    x_end: f32,
) -> ([f32; 4], [f32; 8]) {
    let t = tex.borrow();
    let (x_start, x_end) = (f64::from(x_start), f64::from(x_end));
    let (width, height) = (f64::from(width), f64::from(height));
    let mut dx = f64::from(x) + abs_x + f64::from(t.offset_x);
    let dy = f64::from(y) + abs_y + f64::from(t.offset_y);
    let (mut xs, mut xe) = (f64::from(t.x_start), f64::from(t.x_end));
    let x_tot = xe - xs;
    xs += x_start * x_tot;
    xe -= (1.0 - x_end) * x_tot;
    // `(int)(v * 1000.0) / 1000.0F`
    let cut = |v: f64| (v * 1000.0) as i32 as f32 / 1000.0;
    let (u0, u1) = (cut(xs), cut(xe));
    let (v0, v1) = (cut(f64::from(t.y_start)), cut(f64::from(t.y_end)));
    let mut x2 = dx + width;
    dx += x_start * width;
    x2 -= (1.0 - x_end) * width;
    (
        [dx as f32, dy as f32, (x2 - dx) as f32, height as f32],
        [u0, v0, u1, v0, u1, v1, u0, v1],
    )
}

/// The receiver, which must be the one player
fn me(cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    character_arg(cf, 0)
}

/// The Lua methods of the player this module owns
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.characters.IsoPlayer" {
        return None;
    }
    Some(match name {
        // Say(String), Say(String, float r, g, b, UIFont, float baseRange, String customTag): neither the font nor, for
        // the player's own lines, the colour is used
        "Say" => |s, _, cf, n| {
            me(cf)?;
            let tag = match n {
                2 => Some("default".to_string()),
                8 => string_arg(cf, 7)?,
                _ => return Err(not_ported("IsoGameCharacter.Say with these arguments")),
            };
            let tag = tag.ok_or_else(npe)?;
            // `parseStringForChatBubble(null)` prints its exception and gives back null: an empty line
            let line = string_arg(cf, 1)?.unwrap_or_default();
            say(s, &line, &tag)?;
            Ok(0)
        },
        // getUsername(), (Boolean) and (Boolean, Boolean): `username` outside multiplayer (NOT PORTED: a
        // disguise)
        "getUsername" => |s, _, cf, n| {
            if !(1..=3).contains(&n) {
                want_args(n, true, 0)?;
            }
            me(cf)?;
            let name = s.state.overhead.borrow().username.clone();
            ret(cf, Object::str(&name))
        },
        "SayWhisper" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            me(cf)?;
            say(s, &string_arg(cf, 1)?.unwrap_or_default(), "whisper")?;
            Ok(0)
        },
        "SayShout" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            me(cf)?;
            say(s, &string_arg(cf, 1)?.ok_or_else(npe)?, "shout")?;
            Ok(0)
        },
        // setHaloNote(String), (String, float), (String, int, int, int, float)
        "setHaloNote" => |s, _, cf, n| {
            me(cf)?;
            let str = string_arg(cf, 1)?;
            let (rgb, time) = match n {
                2 => ([0, 255, 0], None),
                3 => ([0, 255, 0], Some(float_arg(cf, 2)?)),
                6 => (
                    [int_arg(cf, 2)?, int_arg(cf, 3)?, int_arg(cf, 4)?],
                    Some(float_arg(cf, 5)?),
                ),
                _ => {
                    return Err(not_ported(
                        "IsoGameCharacter.setHaloNote with these arguments",
                    ))
                }
            };
            set_halo_note(s, str.as_deref(), rgb, time);
            Ok(0)
        },
        "getHaloTimerCount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let o = s.state.overhead.borrow();
            let v = o.halo_note.as_ref().map_or(0.0, |h| h.get_internal_clock());
            drop(o);
            ret_float(cf, v)
        },
        "isSpeaking" | "IsSpeaking" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let v = s
                .state
                .overhead
                .borrow()
                .chat
                .as_ref()
                .is_some_and(|c| c.speaking);
            ret_bool(cf, v)
        },
        "getLastSpokenLine" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let v = s.state.overhead.borrow().last_spoken_line.clone();
            ret_str(cf, v.as_deref())
        },
        _ => return None,
    })
}
