//! zombie.chat.ChatManager: the chats of a single player.
use super::chat_settings::ChatSettings;
use super::ChatMode;

/// zombie.network.chat.ChatType, those a single player has
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatType {
    General,
    Say,
    Shout,
    Radio,
    Admin,
}

impl ChatType {
    /// zombie.network.chat.ChatType.getTitleID
    pub fn get_title_id(self) -> &'static str {
        match self {
            ChatType::General => "UI_chat_general_chat_title_id",
            ChatType::Say => "UI_chat_local_chat_title_id",
            ChatType::Shout => "UI_chat_local_chat_title_id",
            ChatType::Radio => "UI_chat_radio_chat_title_id",
            ChatType::Admin => "UI_chat_admin_chat_title_id",
        }
    }
}

/// zombie.chat.ChatBase as its single player constructor leaves it (no tab, no members, no messages).
#[derive(Clone, Debug, PartialEq)]
pub struct ChatBase {
    /// `ID_NOT_SET`
    pub id: i32,
    pub chat_type: ChatType,
    pub settings: ChatSettings,
    pub mode: ChatMode,
    /// RangeBasedChat.customTag; None for the chats without a range
    pub custom_tag: Option<&'static str>,
}

impl ChatBase {
    /// zombie.chat.ChatBase.<init>(ChatType)
    fn new(chat_type: ChatType, settings: ChatSettings, custom_tag: Option<&'static str>) -> Self {
        ChatBase {
            id: -29_048_394,
            chat_type,
            settings,
            mode: ChatMode::SinglePlayer,
            custom_tag,
        }
    }
}

/// zombie.chat.ChatManager.Stage
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    NotStarted,
    Starting,
    Working,
}

/// zombie.chat.ChatManager, the part a single player uses.
#[derive(Clone, Debug, Default)]
pub struct ChatManager {
    pub single_player_mode: bool,
    pub stage: Stage,
    pub my_nickname: Option<String>,
    pub general_chat: Option<ChatBase>,
    pub say_chat: Option<ChatBase>,
    pub shout_chat: Option<ChatBase>,
    pub radio_chat: Option<ChatBase>,
    pub admin_chat: Option<ChatBase>,
    /// RangeBasedChat.currentPlayerName (its overHeadChat is that player's ChatElement)
    pub current_player_name: String,
}

impl ChatManager {
    /// zombie.chat.ChatManager.init(true, owner) with the owner's username. The faction, safehouse and server chats, the tabs
    /// and the whispers are a client's. NOT PORTED: its log file, "client chat <username>" (LoggerManager).
    pub fn init_single_player(&mut self, username: &str) {
        *self = ChatManager {
            single_player_mode: true,
            stage: Stage::Starting,
            my_nickname: Some(username.to_string()),
            // GeneralChat() and AdminChat() keep the plain settings
            general_chat: Some(ChatBase::new(
                ChatType::General,
                ChatSettings::default(),
                None,
            )),
            say_chat: Some(ChatBase::new(
                ChatType::Say,
                ChatSettings::say(),
                Some("default"),
            )),
            shout_chat: Some(ChatBase::new(
                ChatType::Shout,
                ChatSettings::shout(),
                Some("default"),
            )),
            radio_chat: Some(ChatBase::new(
                ChatType::Radio,
                ChatSettings::radio(),
                Some("radio"),
            )),
            admin_chat: Some(ChatBase::new(
                ChatType::Admin,
                ChatSettings::default(),
                None,
            )),
            current_player_name: username.to_string(),
        };
    }
}
