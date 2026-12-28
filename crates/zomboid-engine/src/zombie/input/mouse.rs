//! zombie.input.Mouse: the statics the UI reads, the cursor position in UI pixels (`x`, `y`: getXA/getYA) and the
//! button states of this update and the last one (`buttonDownStates`, `buttonPrevStates`). The host feeds them
//! (`set`) in place of Mouse.update's GLFW poll. `now_ms` is the host's clock for the double-click test
//! (UIManager.isDoubleClick reads System.currentTimeMillis): outside the simulation core.
#[derive(Clone, Debug, Default)]
pub struct Mouse {
    pub x: i32,
    pub y: i32,
    pub down: [bool; 8],
    pub prev: [bool; 8],
    pub now_ms: i64,
    /// `uiCaptured` (`new boolean[10]`; UIBlockButtonDown sets an entry: NOT PORTED, so it stays false)
    pub ui_captured: [bool; 10],
    /// `timeRightPressed`: seconds the right button has been down
    pub time_right_pressed: f32,
    /// `wheelDelta` (getWheelState): the notches since the last update, positive away from the user
    pub wheel_delta: i32,
    /// the scroll the host has reported since the last update (GLFW's y offsets, summed)
    scrolled: f64,
}

impl Mouse {
    /// Mouse.update: the last states become the previous ones, then the new position and states.
    pub fn set(&mut self, x: i32, y: i32, down: [bool; 8], now_ms: i64) {
        self.prev = self.down;
        self.down = down;
        // GameTime.getRealworldSecondsSinceLastUpdate, from the host's clock
        if down[1] {
            self.time_right_pressed += (now_ms - self.now_ms).max(0) as f32 / 1000.0;
        } else {
            self.time_right_pressed = 0.0;
        }
        self.x = x;
        self.y = y;
        self.now_ms = now_ms;
        // state.getDWheel(), then state.resetDWheel()
        self.wheel_delta = std::mem::take(&mut self.scrolled) as i32;
    }

    /// The host's scroll events, read by the next update.
    pub fn scroll(&mut self, y: f64) {
        self.scrolled += y;
    }

    /// Mouse.getButtonCount (GLFW's 8 buttons)
    pub fn get_button_count(&self) -> usize {
        self.down.len()
    }

    /// Mouse.isButtonDown
    pub fn is_button_down(&self, n: usize) -> bool {
        self.down[n]
    }

    /// Mouse.isButtonPressed
    pub fn is_button_pressed(&self, n: usize) -> bool {
        !self.prev[n] && self.down[n]
    }

    /// Mouse.isButtonDownUICheck: the button's state, clearing `uiCaptured` when up and false while captured. Button 1
    /// returns isRightDelay (`timeRightPressed >= 0.15F`). Out of `buttonDownStates` (8) or of
    /// `uiCaptured` (10) is Java's ArrayIndexOutOfBoundsException, the error's message.
    pub fn is_button_down_ui_check(&mut self, number: i32) -> Result<bool, String> {
        let oob = |len: usize| format!("Index {number} out of bounds for length {len}");
        let i = usize::try_from(number).map_err(|_| oob(self.down.len()))?;
        let b = *self.down.get(i).ok_or_else(|| oob(self.down.len()))?;
        let captured = self.ui_captured.get_mut(i).ok_or_else(|| oob(10))?;
        if !b {
            *captured = false;
        } else if *captured {
            return Ok(false);
        }
        if number == 1 {
            return Ok(self.time_right_pressed >= 0.15);
        }
        Ok(b)
    }

    /// Mouse.isButtonReleased
    pub fn is_button_released(&self, n: usize) -> bool {
        self.prev[n] && !self.down[n]
    }
}
