//! zombie.chat.ChatUtility: the icons chat text may name, and the text with its `*colour*` and `*icon*` marks turned into
//! the codes of the speech bubble and of the chat window.
use std::collections::HashMap;

use crate::java;
use crate::zombie::core::colors::Colors;

/// The statics of zombie.chat.ChatUtility: the icon's name and its texture, by lower-cased name.
#[derive(Clone, Debug, Default)]
pub struct ChatIcons {
    pub allowed_chat_icons: HashMap<String, String>,
    pub allowed_chat_icons_full: HashMap<String, String>,
}

impl ChatIcons {
    /// zombie.chat.ChatUtility.InitAllowedChatIcons: `allowedChatIconsFull` is not cleared.
    pub fn init_allowed_chat_icons(&mut self, icons: Vec<(String, String)>) {
        self.allowed_chat_icons.clear();
        for (val, key) in icons {
            let name = java::to_lower_case(&val);
            self.allowed_chat_icons.insert(name.clone(), val);
            self.allowed_chat_icons_full.insert(name, key);
        }
    }

    /// zombie.chat.ChatUtility.parseStringForChatBubble
    pub fn parse_string_for_chat_bubble(&self, s: &str, colors: &Colors) -> String {
        let s = s.replace("[br/]", "").replace("[cdt=", "");
        let mut out = String::new();
        let mut mark = String::new();
        let (mut opened, mut color_open, mut images) = (false, false, 0);
        for c in s.chars() {
            if c != '*' {
                (if opened { &mut mark } else { &mut out }).push(c);
                continue;
            }
            if !opened {
                opened = true;
                continue;
            }
            let name = std::mem::take(&mut mark);
            let music = java::equals_ignore_case(&name, "music");
            let icon = self.allowed_chat_icons.get(&java::to_lower_case(&name));
            if let Some(color) = get_color_string(&name, false, colors) {
                if color_open {
                    out.push_str("[/]");
                }
                out.push_str(&format!("[col={color}]"));
                opened = false;
                color_open = true;
            } else if images < 10 && (music || icon.is_some()) {
                if color_open {
                    out.push_str("[/]");
                    color_open = false;
                }
                let icon = if music {
                    "music"
                } else {
                    icon.map_or("null", String::as_str)
                };
                out.push_str(&format!("[img={icon}]"));
                opened = false;
                images += 1;
            } else {
                out.push('*');
                out.push_str(&name);
            }
        }
        if opened {
            out.push('*');
            out.push_str(&mark);
            if color_open {
                out.push_str("[/]");
            }
        }
        out
    }

    /// zombie.chat.ChatUtility.parseStringForChatLog. `size` is `Texture.getSharedTexture(name)`'s getWidth and getHeight.
    pub fn parse_string_for_chat_log(
        &self,
        s: &str,
        colors: &Colors,
        size: &mut dyn FnMut(&str) -> Option<(i32, i32)>,
    ) -> String {
        let mut out = String::new();
        let mut mark = String::new();
        let (mut opened, mut color_open, mut images) = (false, false, 0);
        for c in s.chars() {
            if c != '*' {
                (if opened { &mut mark } else { &mut out }).push(c);
                continue;
            }
            if !opened {
                opened = true;
                continue;
            }
            let name = std::mem::take(&mut mark);
            if let Some(color) = get_color_string(&name, true, colors) {
                out.push_str(&format!(" <RGB:{color}>"));
                opened = false;
                color_open = true;
                continue;
            }
            let music = java::equals_ignore_case(&name, "music");
            let icon = self
                .allowed_chat_icons_full
                .get(&java::to_lower_case(&name));
            if images < 10 && (music || icon.is_some()) {
                if color_open {
                    out.push_str(" <RGB:1.0,1.0,1.0>");
                    color_open = false;
                }
                let texture = if music {
                    "Icon_music_notes"
                } else {
                    icon.map_or("null", String::as_str)
                };
                if let Some((w, h)) = size(texture) {
                    let scale = if music { 0.75f32 } else { 0.5 };
                    let (w, h) = ((w as f32 * scale) as i32, (h as f32 * scale) as i32);
                    out.push_str(&format!("<IMAGE:{texture},{w},{h}>"));
                    opened = false;
                    images += 1;
                    continue;
                }
            }
            out.push('*');
            out.push_str(&name);
        }
        if opened {
            out.push('*');
            out.push_str(&mark);
        }
        out
    }
}

/// zombie.chat.ChatUtility.getColorString: a colour's name, or "r,g,b" of 0 to 255.
fn get_color_string(input: &str, do_float: bool, colors: &Colors) -> Option<String> {
    let float = |f: f32| java::float_to_string(f);
    if colors.color_exists(input) {
        let c = colors.get_color_by_name(input)?;
        return Some(if do_float {
            format!("{},{},{}", float(c.r), float(c.g), float(c.b))
        } else {
            let int = |f: f32| (f * 255.0) as i32;
            format!("{},{},{}", int(c.r), int(c.g), int(c.b))
        });
    }
    if input.encode_utf16().count() > 11 || !input.contains(',') {
        return None;
    }
    let split = java::split_char(input, ',');
    let [r, g, b] = split[..] else {
        return None;
    };
    // parseColorInt
    let int = |s| java::parse_int(s).filter(|i| (0..=255).contains(i));
    let (r, g, b) = (int(r)?, int(g)?, int(b)?);
    Some(if do_float {
        let f = |i: i32| float(i as f32 / 255.0);
        format!("{},{},{}", f(r), f(g), f(b))
    } else {
        format!("{r},{g},{b}")
    })
}
