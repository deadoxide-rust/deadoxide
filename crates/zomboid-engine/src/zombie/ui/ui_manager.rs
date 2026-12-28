//! zombie.ui.UIManager: the static lists of top-level UI elements the Lua UI adds and removes. `update` (which moves
//! `toAdd`/`toRemove` into `UI`) and rendering run once per frame; no frame runs headless.
use std::rc::Rc;

use super::ui_element::list_remove;
use crate::se::krka::kahlua::vm::object::Userdata;

/// UIManager's element lists (UIElementInterface objects, by identity).
pub struct UIManager {
    /// `UI`
    pub ui: Vec<Rc<dyn Userdata>>,
    /// `toAdd`
    pub to_add: Vec<Rc<dyn Userdata>>,
    /// `toRemove`
    pub to_remove: Vec<Rc<dyn Userdata>>,
    /// `black` (getBlack/setBlack): "black.png", set by the first render
    pub black: Option<crate::zombie::core::textures::texture::TextureRef>,
    /// `showPausedMessage` (true: read by render's paused message)
    pub show_paused_message: bool,
    /// `suspend` (TISLogoState sets it while the logos show: update and render then do nothing)
    pub suspend: bool,
    /// `Core.currentTextEntryBox`
    pub current_text_entry_box: Option<Rc<dyn Userdata>>,
    /// `lastMouseX`, `lastMouseY`
    pub last_mouse_x: i32,
    pub last_mouse_y: i32,
    /// `uiRenderTimeMS`, `uiRenderIntervalMS` (set by render from System.currentTimeMillis)
    pub ui_render_time_ms: i64,
    pub ui_render_interval_ms: i64,
    /// `uiUpdateTimeMS`, `uiUpdateIntervalMS` (set by the update that ticks)
    pub ui_update_time_ms: i64,
    pub ui_update_interval_ms: i64,
    /// UITransition's clock statics (UpdateAll runs inside render)
    pub transition_clock: super::ui_transition::TransitionClock,
    /// `toTop`, as the desktop Lua UI runtime (`lua::ui_runtime`, from upstream) keeps it. The menu path
    /// (exposed_ui's bringToTop, `lua::ui_input`) reads the ArrayList the exposer published as `UIManager.toTop`
    /// instead; the two are not unified yet.
    pub to_top: Vec<Rc<dyn Userdata>>,
    /// zombie.ui.UIElement.stencilLevel (a static of UIElement, kept with the UI statics; 0 at class load)
    pub stencil_level: i32,
    /// zombie.ui.AtomUI.stencilLevel, its own static
    pub atom_stencil_level: i32,
    /// `playerInventoryUI`, `playerLootUI` (setPlayerInventory; read by isMouseOverInventory, NOT PORTED on this
    /// path). The desktop's live Lua UI keeps its own pair in `lua::ui_runtime`.
    pub player_inventory_ui: Option<Rc<dyn Userdata>>,
    pub player_loot_ui: Option<Rc<dyn Userdata>>,
    /// `playerInventoryTooltip`, `playerLootTooltip` (setPlayerInventoryTooltip)
    pub player_inventory_tooltip: Option<Rc<dyn Userdata>>,
    pub player_loot_tooltip: Option<Rc<dyn Userdata>>,
    /// `visibleAllUi` (setVisibleAllUI; `UIManager.init` sets it true)
    pub visible_all_ui: bool,
    /// `speedControls`' state: the part of zombie.ui.SpeedControls that setGameSpeed and GameTime.isGamePaused touch
    pub speed: SpeedControlsState,
    /// `speedControls` (UIManager.init makes it; null before)
    pub speed_controls: Option<Rc<dyn Userdata>>,
    /// `MoodleUI[0]`, which is also MoodlesUI.getInstance
    pub moodle_ui: Option<Rc<super::moodles_ui::MoodlesUiObject>>,
    /// The black over the screen (`fadeAlpha`, `playerFadeInfo` and their like)
    pub fades: super::screen_fades::ScreenFades,
}

/// zombie.ui.SpeedControls' fields `currentSpeed`, `speedBeforePause`, `multiBeforePause` (the buttons are not ported:
/// PLACEHOLDER, the HUD's speed strip is the imitation). `exists` is `UIManager.getSpeedControls() != null`: the host
/// sets it once the in-game UI is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedControlsState {
    pub exists: bool,
    pub current_speed: i32,
    pub speed_before_pause: i32,
    pub multi_before_pause: f32,
    /// `GameTime.instance.multiplier` as SetCurrentGameSpeed leaves it
    pub multiplier: f32,
    /// The music state SetCurrentGameSpeed asked SoundManager for (the host applies it)
    pub pending_music_state: Option<&'static str>,
}

impl Default for SpeedControlsState {
    fn default() -> Self {
        SpeedControlsState {
            exists: false,
            current_speed: 1,
            speed_before_pause: 1,
            multi_before_pause: 1.0,
            multiplier: 1.0,
            pending_music_state: None,
        }
    }
}

impl SpeedControlsState {
    /// zombie.ui.SpeedControls.SetCurrentGameSpeed (SetCorrectIconStates only moves the buttons: not ported).
    /// zombie.Lua.LuaManager.GlobalObject.setGameSpeed does nothing while there are no speed controls.
    /// `frame_multiplier` is GameTime.getMultiplier() at `multiplier` 1: what the pause keeps in `multiBeforePause`, so the
    /// game goes on from a pause at that multiplier (0.8 at 60 frames a second), as the original does.
    pub fn set_current_game_speed(&mut self, new_speed: i32, frame_multiplier: f32) {
        let mut new_speed = new_speed;
        if self.current_speed > 0 && new_speed == 0 {
            self.pending_music_state = Some("PauseMenu");
        } else if self.current_speed == 0 && new_speed > 0 {
            self.pending_music_state = Some("InGame");
        }
        self.multiplier = 1.0;
        if new_speed == 0 {
            self.speed_before_pause = self.current_speed;
            self.multi_before_pause = frame_multiplier;
        }
        if new_speed == 5 {
            new_speed = self.speed_before_pause;
            self.multiplier = self.multi_before_pause;
        }
        self.current_speed = new_speed;
    }

    /// zombie.GameTime.isGamePaused (single player): `speedControls != null && getCurrentGameSpeed() == 0`
    pub fn is_game_paused(&self) -> bool {
        self.exists && self.current_speed == 0
    }
}

impl Default for UIManager {
    fn default() -> Self {
        UIManager {
            ui: Vec::new(),
            to_add: Vec::new(),
            to_remove: Vec::new(),
            black: None,
            show_paused_message: true,
            current_text_entry_box: None,
            suspend: false,
            last_mouse_x: 0,
            last_mouse_y: 0,
            ui_render_time_ms: 0,
            ui_update_time_ms: 0,
            ui_update_interval_ms: 0,
            ui_render_interval_ms: 0,
            transition_clock: Default::default(),
            to_top: Vec::new(),
            stencil_level: 0,
            atom_stencil_level: 0,
            visible_all_ui: true,
            speed: SpeedControlsState::default(),
            speed_controls: None,
            moodle_ui: None,
            player_inventory_ui: None,
            player_loot_ui: None,
            player_inventory_tooltip: None,
            player_loot_tooltip: None,
            fades: Default::default(),
        }
    }
}

impl UIManager {
    /// zombie.ui.UIManager.getBlack
    pub fn get_black(&self) -> Option<crate::zombie::core::textures::texture::TextureRef> {
        self.black.clone()
    }

    /// zombie.ui.UIManager.setBlack
    pub fn set_black(&mut self, black: Option<crate::zombie::core::textures::texture::TextureRef>) {
        self.black = black;
    }

    /// zombie.ui.UIManager.AddUI: moved to the end of `toRemove` and of `toAdd` (update removes it from UI, then adds
    /// it last).
    pub fn add_ui(&mut self, el: &Rc<dyn Userdata>) {
        list_remove(&mut self.to_remove, el);
        self.to_remove.push(el.clone());
        list_remove(&mut self.to_add, el);
        self.to_add.push(el.clone());
    }

    /// zombie.ui.UIManager.RemoveElement
    pub fn remove_element(&mut self, el: &Rc<dyn Userdata>) {
        list_remove(&mut self.to_add, el);
        list_remove(&mut self.to_remove, el);
        self.to_remove.push(el.clone());
    }

    /// zombie.ui.UIManager.clearArrays
    pub fn clear_arrays(&mut self) {
        self.to_add.clear();
        self.to_remove.clear();
        self.ui.clear();
    }
}
