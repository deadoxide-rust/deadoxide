//! zombie.chat.ChatElement as player 0 sees it: the last spoken lines over their own head, and those of the radios and
//! televisions around them (`get_scramble_value`, `update_device`). NOT PORTED: the lines of other characters.
use super::nine_grid_texture::NineGridTexture;
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::ui::text_draw_object::{SharedTexture, TextDrawObject};
use crate::zombie::ui::text_manager::TextManager;
use crate::zombie::ui::ui_font::UIFont;

/// What a chat allows in its lines (`ChatBase.isAllowBBcode`, ...)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSettings {
    pub bbcode: bool,
    pub images: bool,
    pub icons: bool,
    pub colors: bool,
    pub fonts: bool,
    pub equalize_heights: bool,
}

pub struct ChatElement {
    /// `playerLines[0].chatLines`, the newest first
    pub chat_lines: Vec<TextDrawObject>,
    /// `playerLines[0].lineDisplayTime`
    line_display_time: i32,
    render_at: (i32, i32),
    ignore_radio_lines: bool,
    /// `historyVal`: the older lines' alpha, 1 for the owner
    pub history_val: f32,
    pub has_chat_to_display: bool,
    max_chars_per_line: i32,
    pub say_line: Option<String>,
    pub say_line_tag: Option<String>,
    pub speaking: bool,
    pub speaking_npc: bool,
}

impl ChatElement {
    /// zombie.chat.ChatElement.<init>, setMaxChatLines and setMaxCharsPerLine(75)
    pub fn new(num: i32, tm: &TextManager, texture: SharedTexture<'_>) -> ChatElement {
        let line = |texture: SharedTexture<'_>| {
            let mut t = TextDrawObject::new(0, 0, 0, true, true, true, true, true, true);
            t.set_default_font(UIFont::Medium, tm, &mut *texture);
            t.set_max_chars_per_line(75, tm, texture);
            t
        };
        ChatElement {
            chat_lines: (0..num.clamp(1, 10)).map(|_| line(&mut *texture)).collect(),
            line_display_time: 314,
            render_at: (0, 0),
            ignore_radio_lines: false,
            history_val: 1.0,
            has_chat_to_display: false,
            max_chars_per_line: 75,
            say_line: None,
            say_line_tag: None,
            speaking: false,
            speaking_npc: false,
        }
    }

    /// zombie.chat.ChatElement.addChatLine for the owner (`getScrambleValue` 0)
    #[allow(clippy::too_many_arguments)]
    pub fn add_chat_line(
        &mut self,
        msg: &str,
        color: [f32; 3],
        font: UIFont,
        custom_tag: &str,
        set: LineSettings,
        tm: &TextManager,
        texture: SharedTexture<'_>,
    ) {
        self.add_heard_line(msg, None, color, font, custom_tag, set, tm, texture);
    }

    /// zombie.chat.ChatElement.addChatLine with `getScrambleValue` below 1: `scrambled` is what
    /// `scrambleString(msg, (int) (100 * scramble), true, "...")` left of the line when it is above 0.
    #[allow(clippy::too_many_arguments)]
    pub fn add_heard_line(
        &mut self,
        msg: &str,
        scrambled: Option<&str>,
        color: [f32; 3],
        font: UIFont,
        custom_tag: &str,
        set: LineSettings,
        tm: &TextManager,
        texture: SharedTexture<'_>,
    ) {
        // PlayerLines.getNewLineObject: the last line, cleared, becomes the first
        self.chat_lines.rotate_right(1);
        let line = &mut self.chat_lines[0];
        line.clear();
        line.set_settings(
            set.bbcode,
            set.images,
            set.icons,
            set.colors,
            set.fonts,
            set.equalize_heights,
        );
        line.set_internal_tick_clock(self.line_display_time as f32);
        line.set_custom_tag(custom_tag);
        let [r, g, b] = if scrambled.is_some() { [0.5; 3] } else { color };
        line.set_default_colors(r, g, b, 1.0);
        let shown = scrambled.unwrap_or(msg);
        line.read_string_font(font, Some(shown), self.max_chars_per_line, tm, texture);
        self.say_line = Some(msg.to_string());
        self.say_line_tag = Some(custom_tag.to_string());
        self.has_chat_to_display = true;
    }

    /// zombie.chat.ChatElement.update: updateChatLines, then updateHistory for the owner; `multiplier` is
    /// GameTime.getMultiplier
    pub fn update(&mut self, multiplier: f32) {
        self.update_chat_lines(multiplier);
        self.history_val = if self.has_chat_to_display { 1.0 } else { 0.0 };
    }

    /// zombie.chat.ChatElement.update of another owner than the player: `in_range` is
    /// `playerWithinBounds(player, historyRange)` (None: no player).
    pub fn update_device(&mut self, multiplier: f32, in_range: Option<bool>) {
        self.update_chat_lines(multiplier);
        match in_range {
            _ if !self.has_chat_to_display => self.history_val = 0.0,
            Some(true) if self.history_val != 1.0 => {
                self.history_val = (self.history_val + 0.04).min(1.0);
            }
            Some(false) if self.history_val != 0.0 => {
                self.history_val = (self.history_val - 0.04).max(0.0);
            }
            _ => {}
        }
    }

    /// zombie.chat.ChatElement.clear and PlayerLines.clear
    pub fn clear(&mut self) {
        if !self.has_chat_to_display {
            return;
        }
        self.has_chat_to_display = false;
        for line in &mut self.chat_lines {
            if line.get_internal_clock() > 0.0 {
                line.clear();
                line.update_internal_tick_clock(line.get_internal_clock());
            }
        }
        self.history_val = 0.0;
    }

    /// zombie.chat.ChatElement.updateChatLines
    fn update_chat_lines(&mut self, multiplier: f32) {
        self.speaking = false;
        self.speaking_npc = false;
        let mut found_chat = false;
        if self.has_chat_to_display {
            self.has_chat_to_display = false;
            let mut delta = 1.25 * multiplier;
            for line in &mut self.chat_lines {
                let disptime = line.update_internal_tick_clock(delta);
                if disptime > 0.0 {
                    self.has_chat_to_display = true;
                    if !found_chat && line.get_custom_tag() != "radio" {
                        let alpha = disptime / (self.line_display_time as f32 / 2.0);
                        if alpha >= 1.0 {
                            self.speaking = true;
                        }
                        if alpha >= 0.0 {
                            self.speaking_npc = true;
                        }
                        found_chat = true;
                    }
                    delta *= 1.2;
                }
            }
        }
        if !self.speaking {
            self.say_line = None;
            self.say_line_tag = None;
        }
    }

    /// zombie.chat.ChatElement.renderBatched: whether it joins the render batch
    pub fn render_batched(&mut self, x: i32, y: i32, ignore_radio_lines: bool) -> bool {
        if self.has_chat_to_display {
            self.render_at = (x, y);
            self.ignore_radio_lines = ignore_radio_lines;
        }
        self.has_chat_to_display
    }

    /// zombie.chat.ChatElement.PlayerLines.render. The blend of the backdrop is the one of the UI's layer, as in
    /// [`TextDrawObject::draw_raw`].
    pub fn render(
        &mut self,
        sr: &mut SpriteRenderer,
        screen: (i32, i32),
        backdrop: Option<&NineGridTexture>,
    ) {
        if !self.has_chat_to_display {
            return;
        }
        let mut index = 0;
        for line in &self.chat_lines {
            if !line.get_enabled() {
                continue;
            }
            let (w, h) = (line.get_width(), line.get_height());
            if w > 0 && h > 0 {
                let disptime = line.get_internal_clock();
                if disptime > 0.0 && (line.get_custom_tag() != "radio" || !self.ignore_radio_lines)
                {
                    let mut alpha = disptime / (self.line_display_time as f32 / 4.0);
                    if alpha > 1.0 {
                        alpha = 1.0;
                    }
                    self.render_at.1 -= h + 1;
                    let (x, y) = self.render_at;
                    let outlines = line.get_default_font_enum() != UIFont::Dialogue;
                    if let Some(bd) = backdrop {
                        sr.indie_gl_blend_func_separate(770, 771, 1, 771);
                        bd.render_inner_based(sr, [x - w / 2, y, w, h], [0.0, 0.0, 0.0, 0.4]);
                    }
                    let (dx, dy) = (f64::from(x), f64::from(y));
                    if index == 0 {
                        line.draw(sr, screen, backdrop, dx, dy, outlines, alpha);
                    } else if self.history_val > 0.0 {
                        let a = alpha * self.history_val;
                        line.draw(sr, screen, backdrop, dx, dy, outlines, a);
                    }
                    index += 1;
                }
            } else {
                index += 1;
            }
        }
    }
}

/// One end of zombie.chat.ChatElement.getScrambleValue: where the owner or the player is. `building` and `room` are those
/// of its square (None: no square, `building` None: outside).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hearing {
    pub at: [f32; 3],
    pub has_square: bool,
    pub building: Option<usize>,
    pub room: Option<usize>,
}

/// zombie.chat.ChatElement.playerWithinBounds
pub fn player_within_bounds(owner: [f32; 3], player: [f32; 3], dist: f32) -> bool {
    player[0] > owner[0] - dist
        && player[0] < owner[0] + dist
        && player[1] > owner[1] - dist
        && player[1] < owner[1] + dist
}

/// zombie.chat.ChatElement.getScrambleValue of an owner that is not the player, with getDistance (`useEuclidean` is
/// true for all): 0 the line is heard whole, 1 not at all.
pub fn get_scramble_value(owner: &Hearing, player: &Hearing, base_range: f32) -> f32 {
    let mut m = 1.0f32;
    let mut force_scramble = false;
    let mut force_display = false;
    if owner.has_square && player.has_square {
        let dz = (player.at[2] - owner.at[2]).abs();
        if player.building.is_some() && player.building == owner.building {
            if player.room == owner.room {
                m = (f64::from(m) * 2.0) as f32;
                force_display = true;
            } else if dz < 1.0 {
                m = (f64::from(m) * 2.0) as f32;
            }
        } else if player.building.is_some() || owner.building.is_some() {
            m = (f64::from(m) * 0.5) as f32;
            force_scramble = true;
        }
        if dz >= 1.0 {
            m = (f64::from(m) - f64::from(m) * (f64::from(dz) * 0.25)) as f32;
            force_scramble = true;
        }
    }
    let range = base_range * m;
    let mut scramble = 1.0;
    if m > 0.0 && player_within_bounds(owner.at, player.at, range) {
        let x = f64::from(owner.at[0] - player.at[0]);
        let y = f64::from(owner.at[1] - player.at[1]);
        let dist = (x * x + y * y).sqrt() as f32;
        if dist >= 0.0 && dist < range {
            let full_range = range * 0.6;
            if force_display || (!force_scramble && dist < full_range) {
                scramble = 0.0;
            } else if range - full_range != 0.0 {
                scramble = (dist - full_range) / (range - full_range);
                if scramble < 0.2 {
                    scramble = 0.2;
                }
            }
        }
    }
    scramble
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32, place: Option<(usize, usize)>) -> Hearing {
        Hearing {
            at: [x, 0.0, z],
            has_square: true,
            building: place.map(|p| p.0),
            room: place.map(|p| p.1),
        }
    }

    /// Values worked out by hand from ChatElement.getScrambleValue (base range 10)
    #[test]
    fn how_much_of_a_device_is_heard() {
        let radio = at(0.0, 0.0, Some((1, 1)));
        let heard = |p: Hearing| get_scramble_value(&radio, &p, 10.0);
        // the same room: whole up to twice the range, then nothing
        assert_eq!(heard(at(19.0, 0.0, Some((1, 1)))), 0.0);
        assert_eq!(heard(at(20.0, 0.0, Some((1, 1)))), 1.0);
        // another room of the building: whole up to 12, then more and more scrambled
        assert_eq!(heard(at(11.0, 0.0, Some((1, 2)))), 0.0);
        assert_eq!(heard(at(16.0, 0.0, Some((1, 2)))), 0.5);
        // from outside: half the range, never whole
        assert_eq!(heard(at(1.0, 0.0, None)), 0.2);
        assert_eq!(heard(at(4.0, 0.0, None)), 0.5);
        assert_eq!(heard(at(5.0, 0.0, None)), 1.0);
        // four floors away nothing is left of the range
        assert_eq!(heard(at(0.0, 4.0, Some((1, 2)))), 1.0);
    }
}
