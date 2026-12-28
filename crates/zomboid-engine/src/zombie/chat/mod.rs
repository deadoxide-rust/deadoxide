//! `zombie.chat`: the single player's chats and what the chat text turns into (`chat_manager`, `chat_utility`, literal).
//! The data types below are outlines no code uses yet: NOT PORTED are their classes' methods, the channels of a server,
//! and how a message is sent, shown and drawn.
pub mod chat_element;
pub mod chat_manager;
pub mod chat_settings;
pub mod chat_utility;
pub mod nine_grid_texture;

/// zombie.chat.ChatMode
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatMode {
    ServerMultiPlayer,
    ClientMultiPlayer,
    SinglePlayer,
}

/// zombie.chat.ChatMessage
#[derive(Clone, Debug, PartialEq)]
pub struct ChatMessage {
    pub author: String,
    pub text: String,
    pub text_color: [f32; 4],
    pub datetime_ms: i64,
    pub radio_channel: i32,
    pub server_alert: bool,
    pub server_author: bool,
    pub over_head_speech: bool,
    pub custom_tag: Option<String>,
}

impl ChatMessage {
    /// zombie.chat.ChatMessage.getAuthor
    pub fn get_author(&self) -> &str {
        &self.author
    }

    /// zombie.chat.ChatMessage.getText
    pub fn get_text(&self) -> &str {
        &self.text
    }

    /// zombie.chat.ChatMessage.setText
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
    }
}

/// zombie.chat.ServerChatMessage
#[derive(Clone, Debug, PartialEq)]
pub struct ServerChatMessage {
    pub base: ChatMessage,
}

impl ServerChatMessage {
    pub fn get_author(&self) -> &str {
        "Server"
    }
}

/// zombie.chat.ChatTab
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatTab {
    pub id: i16,
    pub title_id: String,
    pub contained_chats: Vec<i32>,
}

/// zombie.chat.ChatElementOwner
pub trait ChatElementOwner {
    fn get_x(&self) -> f32;
    fn get_y(&self) -> f32;
    fn get_z(&self) -> f32;
}

/// zombie.chat.ChatElement
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatElement {
    pub history_val: f32,
    pub say_line: Option<String>,
    pub speaking: bool,
}

impl ChatElement {
    /// zombie.chat.ChatElement.addChatLine
    pub fn add_chat_line(&mut self, msg: impl Into<String>) {
        self.say_line = Some(msg.into());
        self.speaking = true;
    }

    /// zombie.chat.ChatElement.clear
    pub fn clear(&mut self) {
        self.say_line = None;
        self.speaking = false;
    }
}

/// zombie.chat.NineGridTexture
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NineGridTexture {
    pub outer: i32,
    pub base_name: String,
}

/// zombie.chat.WhisperChatCreation
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WhisperChatCreation {
    pub dest_player_name: String,
    pub messages: Vec<String>,
}
