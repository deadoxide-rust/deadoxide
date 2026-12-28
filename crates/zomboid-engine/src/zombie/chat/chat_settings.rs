//! zombie.chat.ChatSettings, and the default settings of the chats a single player has.
use crate::zombie::core::color::Color;
use crate::zombie::ui::ui_font::UIFont;

/// zombie.chat.ChatSettings.FontSize
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontSize {
    NotDefine,
    Small,
    Medium,
    Large,
}

/// zombie.chat.ChatSettings
#[derive(Clone, Debug, PartialEq)]
pub struct ChatSettings {
    pub unique: bool,
    pub font_color: Color,
    pub font: UIFont,
    pub font_size: FontSize,
    pub bold: bool,
    pub allow_images: bool,
    pub allow_chat_icons: bool,
    pub allow_colors: bool,
    pub allow_fonts: bool,
    pub allow_bbcode: bool,
    pub equalize_line_heights: bool,
    pub show_author: bool,
    pub show_timestamp: bool,
    pub show_chat_title: bool,
    pub use_only_active_tab: bool,
    /// -1 is `infinityRange`
    pub range: f32,
    pub zombie_attraction_range: f32,
}

const WHITE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

impl Default for ChatSettings {
    /// zombie.chat.ChatSettings.<init>()
    fn default() -> Self {
        ChatSettings {
            unique: true,
            font_color: WHITE,
            font: UIFont::Dialogue,
            font_size: FontSize::Medium,
            bold: true,
            allow_images: false,
            allow_chat_icons: false,
            allow_colors: false,
            allow_fonts: false,
            allow_bbcode: false,
            equalize_line_heights: false,
            show_author: true,
            show_timestamp: true,
            show_chat_title: true,
            use_only_active_tab: false,
            range: -1.0,
            zombie_attraction_range: -1.0,
        }
    }
}

impl ChatSettings {
    /// zombie.chat.defaultChats.SayChat.getDefaultSettings
    pub fn say() -> Self {
        ChatSettings {
            allow_colors: true,
            allow_chat_icons: true,
            allow_images: true,
            allow_bbcode: true,
            equalize_line_heights: true,
            range: 30.0,
            zombie_attraction_range: 15.0,
            ..Self::default()
        }
    }

    /// zombie.chat.defaultChats.ShoutChat.getDefaultSettings
    pub fn shout() -> Self {
        ChatSettings {
            font_color: Color::from_ints(255, 51, 51, 255),
            equalize_line_heights: true,
            range: 60.0,
            ..Self::default()
        }
    }

    /// zombie.chat.defaultChats.RadioChat.getDefaultSettings
    pub fn radio() -> Self {
        ChatSettings {
            // Color.lightGray
            font_color: Color {
                r: 0.7,
                g: 0.7,
                b: 0.7,
                a: 1.0,
            },
            show_author: false,
            allow_colors: true,
            allow_bbcode: true,
            allow_chat_icons: true,
            ..Self::default()
        }
    }

    /// zombie.chat.ChatSettings.getZombieAttractionRange
    pub fn get_zombie_attraction_range(&self) -> f32 {
        if self.zombie_attraction_range == -1.0 {
            self.range
        } else {
            self.zombie_attraction_range
        }
    }
}
