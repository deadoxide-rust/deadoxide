//! zombie.characters.TimedInputHandler and the keyboard part of zombie.characters.component.CharacterInputComponent and
//! IsoPlayer's input state: aim, run and sprint, held or toggled, and the double tap that sprints. The controller is
//! NOT PORTED.

/// TimedInputHandler.MAX_CLICK_TIME, milliseconds
const MAX_CLICK_TIME: i64 = 400;

/// zombie.characters.TimedInputHandler
#[derive(Clone, Copy, Debug, Default)]
pub struct TimedInputHandler {
    key_down: bool,
    key_pressed: bool,
    key_released: bool,
    key_clicked: bool,
    key_is_mouse: bool,
    key_was_mouse: bool,
    muted: bool,
    key_down_ms: i64,
}

impl TimedInputHandler {
    /// zombie.characters.TimedInputHandler.updateState, with the callbacks' answers. `now`: System.currentTimeMillis.
    pub fn update_state(&mut self, now: i64, key_down: bool, key_is_mouse: bool, muted: bool) {
        self.key_down = key_down;
        self.key_is_mouse = key_is_mouse;
        self.key_pressed = self.key_down && self.key_down_ms == 0;
        self.key_released = !self.key_down && self.key_down_ms != 0;
        self.key_clicked = self.key_released && now - self.key_down_ms < MAX_CLICK_TIME;
        if self.key_pressed {
            self.key_was_mouse = self.key_is_mouse;
        }
        if self.key_pressed {
            self.key_down_ms = now;
        } else if self.key_released {
            self.key_down_ms = 0;
        }
        if self.muted != muted {
            self.muted = self.key_down || self.key_released || muted;
        }
    }

    /// zombie.characters.TimedInputHandler.isKeyPressed
    pub fn is_key_pressed(&self) -> bool {
        !self.muted && self.key_pressed
    }

    /// zombie.characters.TimedInputHandler.isKeyReleased
    pub fn is_key_released(&self) -> bool {
        !self.muted && self.key_released
    }

    /// zombie.characters.TimedInputHandler.isKeyClicked
    pub fn is_key_clicked(&self) -> bool {
        !self.muted && self.key_clicked
    }

    /// zombie.characters.TimedInputHandler.wasMouseKey
    pub fn was_mouse_key(&self) -> bool {
        self.key_was_mouse
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }
}

/// The keys of one frame and the options about them.
#[derive(Clone, Copy, Debug, Default)]
pub struct InputKeys {
    /// `isAimKeyDownInternal`, `CharacterInputKeyBinding.Aim.isMouseKey`
    pub aim: bool,
    pub aim_is_mouse: bool,
    /// `isRunButtonDown`, `isSprintButtonDown`
    pub run: bool,
    pub sprint: bool,
    /// `isToggleToAim`, `isToggleToRun`, `isToggleToSprint`, `isOptiondblTapJogToSprint`
    pub toggle_to_aim: bool,
    pub toggle_to_run: bool,
    pub toggle_to_sprint: bool,
    pub double_tap_to_sprint: bool,
    /// The animation variable ClimbWindowStarted or ClimbFenceStarted
    pub climbing: bool,
    /// The animation variable BumpFallType is not empty
    pub bump_fall: bool,
}

/// CharacterInputComponent's toggles and what IsoPlayer.UpdateInputState makes of the keys.
#[derive(Clone, Copy, Debug, Default)]
pub struct CharacterInput {
    toggle_aim: TimedInputHandler,
    toggle_sprint: TimedInputHandler,
    toggle_run: TimedInputHandler,
    force_aim: bool,
    force_run: bool,
    force_sprint: bool,
    was_run: bool,
    pressed_run: bool,
    pressed_run_timer: f32,
    pub aiming: bool,
    pub running: bool,
    pub sprinting: bool,
}

impl CharacterInput {
    /// zombie.characters.component.CharacterInputComponent.updateToggleButtons, then the part of
    /// zombie.characters.IsoPlayer.UpdateInputState about aiming, running and sprinting; once a frame.
    pub fn update(&mut self, now: i64, k: &InputKeys) {
        self.update_toggle_to_aim(now, k);
        self.update_toggle_to_run(now, k);
        self.update_toggle_to_sprint(now, k);
        self.update_input_state(k);
        self.was_run = k.run;
    }

    /// zombie.characters.IsoPlayer.updateInternal2: no move direction (`playerMoveDir` 0, 0) ends a toggled run and
    /// sprint.
    pub fn stand_still(&mut self) {
        self.force_run = false;
        self.force_sprint = false;
    }

    /// zombie.characters.component.CharacterInputComponent.isAnyAimKeyDown, of the keyboard
    pub fn is_any_aim_key_down(&self, aim_key: bool) -> bool {
        self.force_aim || aim_key
    }

    /// zombie.characters.component.CharacterInputComponent.updateToggleToAim
    fn update_toggle_to_aim(&mut self, now: i64, k: &InputKeys) {
        let (down, mouse) = (k.toggle_to_aim && k.aim, k.toggle_to_aim && k.aim_is_mouse);
        let t = &mut self.toggle_aim;
        t.update_state(now, down, mouse, !k.toggle_to_aim);
        if t.is_muted() {
            self.force_aim = false;
        } else if t.is_key_released() && t.was_mouse_key() != t.is_key_clicked() {
            self.force_aim = !self.force_aim;
        }
    }

    /// zombie.characters.component.CharacterInputComponent.updateToggleToRun
    fn update_toggle_to_run(&mut self, now: i64, k: &InputKeys) {
        let t = &mut self.toggle_run;
        t.update_state(now, k.toggle_to_run && k.run, false, !k.toggle_to_run);
        if t.is_muted() || k.climbing {
            self.force_run = false;
        } else if t.is_key_clicked() {
            self.force_run = !self.force_run;
        }
    }

    /// zombie.characters.component.CharacterInputComponent.updateToggleToSprint
    fn update_toggle_to_sprint(&mut self, now: i64, k: &InputKeys) {
        let t = &mut self.toggle_sprint;
        let down = k.toggle_to_sprint && k.sprint;
        t.update_state(now, down, false, !k.toggle_to_sprint);
        if t.is_muted() || k.climbing {
            self.force_sprint = false;
        } else if t.is_key_clicked() {
            self.force_sprint = !self.force_sprint;
        }
    }

    /// zombie.characters.IsoPlayer.UpdateInputState on the keyboard; `isAllowRun` and `isAllowSprint` hold.
    fn update_input_state(&mut self, k: &InputKeys) {
        self.aiming = (self.force_aim || k.aim) && !k.bump_fall;
        self.running = k.run;
        if !k.double_tap_to_sprint {
            if k.sprint {
                self.sprinting = true;
                self.pressed_run_timer = 1.0;
            } else {
                self.sprinting = false;
            }
        } else {
            if !self.was_run && k.run && self.pressed_run_timer < 30.0 && self.pressed_run {
                self.sprinting = true;
            }
            if self.was_run && !k.run {
                self.sprinting = false;
                self.pressed_run = true;
            }
            if !self.running {
                self.sprinting = false;
            }
            if self.pressed_run {
                self.pressed_run_timer += 1.0;
            }
            if self.pressed_run_timer > 30.0 {
                self.pressed_run_timer = 0.0;
                self.pressed_run = false;
            }
        }
        if self.running || self.sprinting {
            self.force_aim = false;
        }
        if self.force_aim {
            self.aiming = true;
        }
        if self.force_run {
            self.running = true;
        }
        if self.force_sprint {
            self.sprinting = true;
        }
    }
}
