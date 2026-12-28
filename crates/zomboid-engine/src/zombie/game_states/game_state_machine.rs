//! zombie.gameStates.GameStateMachine, its StateAction and the GameState base class it drives. A state is a copyable
//! handle `S`; its virtual methods are the host's `GameStates<S>`, which gets the machine back (the Java states reach
//! it through GameWindow.states). Java's exceptions are `Err`, with the machine left as the throw leaves it.

/// zombie.gameStates.GameStateMachine.StateAction
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateAction {
    Continue,
    Remain,
    Yield,
}

impl StateAction {
    pub fn name(self) -> &'static str {
        match self {
            StateAction::Continue => "Continue",
            StateAction::Remain => "Remain",
            StateAction::Yield => "Yield",
        }
    }
}

/// zombie.gameStates.GameState: the defaults here are the base class's methods.
pub trait GameStates<S: Copy> {
    /// `getClass().getName()`, for the machine's console lines
    fn class_name(&self, state: S) -> String;
    /// System.out.println
    fn println(&mut self, line: &str);

    /// zombie.gameStates.GameState.enter
    fn enter(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<(), String> {
        Ok(())
    }
    /// zombie.gameStates.GameState.exit
    fn exit(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<(), String> {
        Ok(())
    }
    /// zombie.gameStates.GameState.render
    fn render(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<(), String> {
        Ok(())
    }
    /// zombie.gameStates.GameState.redirectState
    fn redirect_state(
        &mut self,
        _m: &mut GameStateMachine<S>,
        _state: S,
    ) -> Result<Option<S>, String> {
        Ok(None)
    }
    /// zombie.gameStates.GameState.update
    fn update(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<StateAction, String> {
        Ok(StateAction::Continue)
    }
    /// zombie.gameStates.GameState.yield
    fn yield_state(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<(), String> {
        Ok(())
    }
    /// zombie.gameStates.GameState.reenter
    fn reenter(&mut self, _m: &mut GameStateMachine<S>, _state: S) -> Result<(), String> {
        Ok(())
    }
}

/// zombie.gameStates.GameStateMachine's fields.
#[derive(Clone, Debug)]
pub struct GameStateMachine<S> {
    pub firstrun: bool,
    pub do_loop: bool,
    pub state_index: i32,
    pub loop_to_state: i32,
    pub states: Vec<S>,
    yield_stack: Vec<S>,
    pub current: Option<S>,
    pub force_next: Option<S>,
}

impl<S> Default for GameStateMachine<S> {
    fn default() -> Self {
        GameStateMachine {
            firstrun: true,
            do_loop: true,
            state_index: 0,
            loop_to_state: 0,
            states: Vec::new(),
            yield_stack: Vec::new(),
            current: None,
            force_next: None,
        }
    }
}

impl<S: Copy> GameStateMachine<S> {
    /// zombie.gameStates.GameStateMachine.render
    pub fn render<H: GameStates<S>>(&mut self, h: &mut H) -> Result<(), String> {
        match self.current {
            Some(c) => h.render(self, c),
            None => Ok(()),
        }
    }

    /// zombie.gameStates.GameStateMachine.update
    pub fn update<H: GameStates<S>>(&mut self, h: &mut H) -> Result<(), String> {
        if self.states.is_empty() {
            let Some(f) = self.force_next else {
                return Ok(());
            };
            self.states.push(f);
            self.force_next = None;
        }
        if self.firstrun {
            if self.current.is_none() {
                self.current = Some(self.state(self.state_index)?);
            }
            let c = self.current_state()?;
            h.enter(self, c)?;
            self.firstrun = false;
        }
        if self.current.is_none() {
            if !self.do_loop {
                return Ok(());
            }
            self.state_index = self.loop_to_state;
            if self.states.is_empty() {
                return Ok(());
            }
            let c = self.state(self.state_index)?;
            self.current = Some(c);
            h.enter(self, c)?;
        }
        let Some(c) = self.current else {
            return Ok(());
        };
        let next;
        if self.force_next.is_some() {
            h.println(&format!("STATE: exit {}", h.class_name(c)));
            h.exit(self, c)?;
            // read after exit, which may have replaced it
            next = self.force_next.take();
        } else {
            match h.update(self, c)? {
                StateAction::Continue => {
                    let c = self.current_state()?;
                    h.println(&format!("STATE: exit {}", h.class_name(c)));
                    h.exit(self, c)?;
                    if let Some(c) = self.yield_stack.pop() {
                        self.current = Some(c);
                        h.println(&format!("STATE: reenter {}", h.class_name(c)));
                        return h.reenter(self, c);
                    }
                    let c = self.current_state()?;
                    next = h.redirect_state(self, c)?;
                }
                StateAction::Remain => return Ok(()),
                StateAction::Yield => {
                    let c = self.current_state()?;
                    h.println(&format!("STATE: yield {}", h.class_name(c)));
                    h.yield_state(self, c)?;
                    let c = self.current_state()?;
                    self.yield_stack.push(c);
                    next = h.redirect_state(self, c)?;
                }
            }
        }
        match next {
            None => {
                self.state_index = self.state_index.wrapping_add(1);
                if self.state_index < self.states.len() as i32 {
                    let c = self.state(self.state_index)?;
                    self.current = Some(c);
                    h.enter(self, c)?;
                } else {
                    self.current = None;
                }
            }
            Some(n) => {
                // current changes only after enter returns
                h.enter(self, n)?;
                self.current = Some(n);
            }
        }
        Ok(())
    }

    /// zombie.gameStates.GameStateMachine.forceNextState
    pub fn force_next_state(&mut self, state: Option<S>) {
        self.force_next = state;
    }

    /// `this.states.get(i)`
    fn state(&self, i: i32) -> Result<S, String> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.states.get(i).copied())
            .ok_or_else(|| {
                format!(
                    "java.lang.IndexOutOfBoundsException: Index {i} out of bounds for length {}",
                    self.states.len()
                )
            })
    }

    /// `this.current` where Java calls a method on it
    fn current_state(&self) -> Result<S, String> {
        self.current
            .ok_or_else(|| "java.lang.NullPointerException".to_string())
    }
}
