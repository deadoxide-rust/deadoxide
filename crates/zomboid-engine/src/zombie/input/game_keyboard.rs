//! zombie.input.GameKeyboard's statics and the KeyboardState it reads (fed by the host: LWJGL key codes, 256 of
//! them). The update, which calls the UI and fires the Lua events, is `zombie::lua::ui_input::game_keyboard_update`.

/// One event of org.lwjglx.input.KeyEventQueue: a key's press, repeat (`down`) or release with no character, or a
/// character typed with key 0
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyEvent {
    pub key: i32,
    pub down: bool,
    pub character: u16,
}

/// GameKeyboard's statics and the polled KeyboardState.
#[derive(Clone, Debug)]
pub struct GameKeyboard {
    /// KeyboardState.isCreated (false: no keyboard was polled; the update then only swaps the cache)
    pub state_created: bool,
    /// KeyboardState.keyDownStates, by LWJGL key code
    pub state: [bool; 256],
    /// The events polled with `state`, for Core.updateKeyboard
    pub events: Vec<KeyEvent>,
    /// `down`, `lastDown`, `eatKey` (null until the first update with a created keyboard)
    pub down: Option<Vec<bool>>,
    pub last_down: Vec<bool>,
    pub eat_key: Vec<bool>,
    pub no_events_while_loading: bool,
    pub do_lua_key_pressed: bool,
}

impl Default for GameKeyboard {
    fn default() -> Self {
        GameKeyboard {
            state_created: false,
            state: [false; 256],
            events: Vec::new(),
            down: None,
            last_down: Vec::new(),
            eat_key: Vec::new(),
            no_events_while_loading: false,
            do_lua_key_pressed: true,
        }
    }
}

impl GameKeyboard {
    /// The host's poll: the keys down now (LWJGL codes); marks the keyboard created.
    pub fn set_state(&mut self, keys_down: &[usize]) {
        self.state_created = true;
        self.state = [false; 256];
        for &k in keys_down {
            if let Some(s) = self.state.get_mut(k) {
                *s = true;
            }
        }
    }

    /// zombie.input.GameKeyboard.isKeyDown
    pub fn is_key_down(&self, key: usize) -> bool {
        self.down
            .as_ref()
            .is_some_and(|d| d.get(key).copied().unwrap_or(false))
    }
}
