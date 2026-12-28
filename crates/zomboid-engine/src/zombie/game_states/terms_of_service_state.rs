//! zombie.gameStates.TermsOfServiceState: the start-up state that lets the Lua UI (ISTermsOfServiceUI) ask for the
//! terms of service; Lua tells it through `fromLua0` whether it made its window and when to leave.
use std::cell::RefCell;

use crate::se::krka::kahlua::vm::object::Throwable;
use crate::zombie::game_states::game_state_machine::StateAction;
use crate::zombie::ui::ui_manager::UIManager;

/// The calls TermsOfServiceState.render makes, in the host (Core's frame methods and UIManager.render).
pub trait Frame {
    fn start_frame(&mut self);
    fn end_frame(&mut self);
    fn start_frame_ui(&mut self) -> bool;
    fn ui_render(&mut self) -> Result<(), String>;
    fn end_frame_ui(&mut self);
}

/// zombie.gameStates.TermsOfServiceState's fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TermsOfServiceState {
    pub exit: bool,
    pub created: bool,
}

impl TermsOfServiceState {
    /// zombie.gameStates.TermsOfServiceState.fromLua0: "created" and "exit" set their flag; any other name is an
    /// IllegalArgumentException (a null name, the string switch's NullPointerException).
    pub fn from_lua0(&mut self, func: Option<&str>) -> Result<(), Throwable> {
        match func {
            Some("created") => self.created = true,
            Some("exit") => self.exit = true,
            Some(f) => {
                return Err(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some(format!("unhandled \"{f}\"")),
                })
            }
            None => {
                return Err(Throwable::Java {
                    class: "java.lang.NullPointerException",
                    message: None,
                })
            }
        }
        Ok(())
    }

    /// zombie.gameStates.TermsOfServiceState.enter: `triggerEvent("OnGameStateEnter", this)` (`trigger`; its Lua calls
    /// `fromLua0` on `this`, so no borrow is held meanwhile), then without a window made by Lua the state leaves at once.
    pub fn enter(
        this: &RefCell<Self>,
        trigger: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        trigger()?;
        let mut s = this.borrow_mut();
        if !s.created {
            s.exit = true;
        }
        Ok(())
    }

    /// zombie.gameStates.TermsOfServiceState.exit
    pub fn exit(ui: &mut UIManager) {
        ui.clear_arrays();
    }

    /// zombie.gameStates.TermsOfServiceState.update
    pub fn update(&self) -> StateAction {
        if self.exit {
            StateAction::Continue
        } else {
            StateAction::Remain
        }
    }

    /// zombie.gameStates.TermsOfServiceState.render
    pub fn render(frame: &mut impl Frame) -> Result<(), String> {
        frame.start_frame();
        frame.end_frame();
        if frame.start_frame_ui() {
            frame.ui_render()?;
        }
        frame.end_frame_ui();
        Ok(())
    }
}
