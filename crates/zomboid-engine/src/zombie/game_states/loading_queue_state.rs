//! zombie.gameStates.LoadingQueueState: the server's login queue, between the main menu and the GameLoadingState. In
//! single player `update` answers Continue at once and `redirectState` makes the GameLoadingState. The network
//! (GameClient, its connection, ConnectionManager), the joypad, the keyboard, SoundManager and LoadingQueueUI are the
//! host's `LoadingQueueHost` (none of them but the keyboard is ported, so no client state runs this yet). Not ported:
//! GameLoadingState (redirectState answers which state to make) and `UIManager.useUiFbo` (false in the port).
use crate::zombie::game_states::game_state_machine::StateAction;
use crate::zombie::game_states::terms_of_service_state::Frame;

/// What LoadingQueueState reads and calls outside its own fields.
pub trait LoadingQueueHost: Frame {
    /// The HashMap onPlaceInQueue hands to LoadingQueueUI.
    type ServerInformation;

    /// GameClient.client
    fn client(&self) -> bool;
    fn set_client(&mut self, client: bool);
    /// GameClient.connection != null
    fn has_connection(&self) -> bool;
    /// GameClient.connection = null
    fn clear_connection(&mut self);
    /// GameClient.instance.connected
    fn connected(&self) -> bool;
    fn set_connected(&mut self, connected: bool);
    /// GameClient.instance.sendLoginQueueRequest(); Err: it threw
    fn send_login_queue_request(&mut self) -> Result<(), String>;
    /// GameClient.connection.forceDisconnect(reason)
    fn force_disconnect(&mut self, reason: &str);
    /// ConnectionManager.getInstance().process()
    fn process_connections(&mut self);
    /// GameWindow.activatedJoyPad != null && it isAPressed()
    fn joypad_a_pressed(&self) -> bool;
    /// GameKeyboard.isKeyDownRaw
    fn key_down_raw(&self, key: i32) -> bool;
    /// SoundManager.instance.setMusicState
    fn set_music_state(&mut self, state: &str);
    /// DebugType.General.warn
    fn warn(&mut self, message: &str);
    /// DebugType.General.printException(e, "", LogSeverity.Warning)
    fn print_exception(&mut self, error: &str);
    /// SpriteRenderer.instance.renderi of the black screen quad
    fn render_black_screen(&mut self);
    /// MainScreenState.instance.renderBackground()
    fn render_background(&mut self);
    /// ActiveMods.renderUI
    fn active_mods_render_ui(&mut self);
    /// LoadingQueueUI.render
    fn queue_ui_render(&mut self);
    /// LoadingQueueUI.setPlaceInQueue
    fn queue_ui_set_place(&mut self, place: i32);
    /// LoadingQueueUI.setServerInformation
    fn queue_ui_set_server_information(&mut self, information: Self::ServerInformation);
}

/// The state redirectState makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadingQueueRedirect {
    /// `new MainScreenState()`
    MainScreen,
    /// `new GameLoadingState()`
    GameLoading,
}

/// zombie.gameStates.LoadingQueueState's fields (cancel, done and placeInQueue are statics in the original).
#[derive(Clone, Debug)]
pub struct LoadingQueueState {
    pub cancel: bool,
    pub done: bool,
    pub place_in_queue: i32,
    pub a_button_down: bool,
}

impl Default for LoadingQueueState {
    fn default() -> Self {
        LoadingQueueState {
            cancel: false,
            done: false,
            place_in_queue: -1,
            a_button_down: false,
        }
    }
}

impl LoadingQueueState {
    /// zombie.gameStates.LoadingQueueState.enter
    pub fn enter(&mut self, h: &mut impl LoadingQueueHost) {
        self.cancel = false;
        self.done = false;
        self.place_in_queue = -1;
        self.a_button_down = h.joypad_a_pressed();
        h.set_music_state("Loading");
        if h.client() {
            if let Err(e) = h.send_login_queue_request() {
                h.print_exception(&e);
                self.cancel = true;
                self.done = true;
            }
        }
    }

    /// zombie.gameStates.LoadingQueueState.redirectState
    pub fn redirect_state(&self) -> LoadingQueueRedirect {
        if self.cancel {
            LoadingQueueRedirect::MainScreen
        } else {
            LoadingQueueRedirect::GameLoading
        }
    }

    /// zombie.gameStates.LoadingQueueState.render: black, and over it the menu and the queue's panel once the server
    /// gave a place.
    pub fn render(&self, h: &mut impl LoadingQueueHost) -> Result<(), String> {
        h.start_frame();
        h.end_frame();
        h.start_frame_ui();
        h.render_black_screen();
        if self.place_in_queue >= 0 {
            h.render_background();
            h.ui_render()?;
            h.active_mods_render_ui();
            h.queue_ui_render();
        }
        h.end_frame_ui();
        Ok(())
    }

    /// zombie.gameStates.LoadingQueueState.update
    pub fn update(&mut self, h: &mut impl LoadingQueueHost) -> StateAction {
        if !h.client() {
            return StateAction::Continue;
        }
        if !h.has_connection() {
            h.warn("Connection lost");
            self.cancel = true;
            self.done = true;
        }
        let mut a_button = h.joypad_a_pressed();
        if a_button {
            if self.a_button_down {
                a_button = false;
            }
        } else {
            self.a_button_down = false;
        }
        if a_button || h.key_down_raw(1) || !h.connected() {
            self.cancel = true;
            h.set_music_state("MainMenu");
            if h.has_connection() {
                h.set_connected(false);
                h.set_client(false);
                h.force_disconnect("loading-queue-canceled");
                h.clear_connection();
                h.process_connections();
            }
            StateAction::Continue
        } else if self.done {
            StateAction::Continue
        } else {
            StateAction::Remain
        }
    }

    /// zombie.gameStates.LoadingQueueState.onConnectionImmediate
    pub fn on_connection_immediate(&mut self) {
        self.done = true;
    }

    /// zombie.gameStates.LoadingQueueState.onPlaceInQueue
    pub fn on_place_in_queue<H: LoadingQueueHost>(
        &mut self,
        h: &mut H,
        place: i32,
        information: H::ServerInformation,
    ) {
        self.place_in_queue = place;
        h.queue_ui_set_place(place);
        h.queue_ui_set_server_information(information);
    }
}
