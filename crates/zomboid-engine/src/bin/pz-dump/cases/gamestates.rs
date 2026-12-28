//! pz-dump gamestates: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// `pz-dump gamestates <game> <cases>`: GameStatesProbe's commands over zombie::game_states::game_state_machine and
/// terms_of_service_state, printed in its format.
pub fn gamestates(cases: &Path) -> Result<String, String> {
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::fmt::Write as _;
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::vm::object::Throwable;
    use zomboid_engine::zombie::game_states::game_state_machine::{
        GameStateMachine, GameStates, StateAction,
    };
    use zomboid_engine::zombie::game_states::terms_of_service_state::{Frame, TermsOfServiceState};

    const IDS: [&str; 7] = ["A", "B", "C", "D", "E", "F", "TOS"];
    const TOS: usize = 6;
    fn handle(id: &str) -> Option<usize> {
        IDS.iter().position(|&i| i == id)
    }
    fn id(s: Option<usize>) -> &'static str {
        s.map_or("-", |s| IDS[s])
    }

    #[derive(Default)]
    struct Script {
        actions: VecDeque<StateAction>,
        redirect: Option<usize>,
        on: HashMap<String, Option<usize>>,
    }

    #[derive(Default)]
    struct Host {
        out: String,
        scripts: [Script; 6],
        tos: Rc<RefCell<TermsOfServiceState>>,
        lua: Vec<String>,
        no_start_ui: bool,
    }

    impl Host {
        fn called(&mut self, m: &mut GameStateMachine<usize>, s: usize, what: &str) {
            let _ = writeln!(self.out, "{}.{what}", IDS[s]);
            if let Some(&f) = self.scripts[s].on.get(what) {
                m.force_next_state(f);
            }
        }

        #[allow(clippy::wrong_self_convention)] // named after the states' Java fromLua0/fromLua1 hooks
        fn from_lua(&mut self, func: &str) {
            let arg = match func {
                "<null>" => None,
                "<empty>" => Some(""),
                f => Some(f),
            };
            let r = self.tos.borrow_mut().from_lua0(arg);
            let _ = match r {
                Ok(()) => writeln!(self.out, "fromLua0 {func} null"),
                Err(Throwable::Java { class, message }) => match message {
                    Some(m) => writeln!(self.out, "fromLua0 {func} {class}: {m}"),
                    None => writeln!(self.out, "fromLua0 {func} {class}"),
                },
                Err(e) => writeln!(self.out, "fromLua0 {func} {e:?}"),
            };
        }

        fn fields(&mut self, m: &GameStateMachine<usize>) {
            let list: Vec<&str> = m.states.iter().map(|&s| IDS[s]).collect();
            let t = *self.tos.borrow();
            let _ = writeln!(
                self.out,
                "= {} {} {} {} {} {} [{}] tos {} {}",
                m.firstrun,
                m.do_loop,
                m.state_index,
                m.loop_to_state,
                id(m.current),
                id(m.force_next),
                list.join(", "),
                t.created,
                t.exit
            );
        }
    }

    impl GameStates<usize> for Host {
        fn class_name(&self, s: usize) -> String {
            if s == TOS {
                "zombie.gameStates.TermsOfServiceState".into()
            } else {
                "GameStatesProbe$Scripted".into()
            }
        }
        fn println(&mut self, line: &str) {
            let _ = writeln!(self.out, "{line}");
        }
        fn enter(&mut self, m: &mut GameStateMachine<usize>, s: usize) -> Result<(), String> {
            if s != TOS {
                self.called(m, s, "enter");
                return Ok(());
            }
            let tos = self.tos.clone();
            TermsOfServiceState::enter(&tos, || {
                self.out.push_str("triggerEvent OnGameStateEnter TOS\n");
                for f in self.lua.clone() {
                    self.from_lua(&f);
                }
                Ok(())
            })
        }
        fn exit(&mut self, m: &mut GameStateMachine<usize>, s: usize) -> Result<(), String> {
            if s == TOS {
                // TermsOfServiceState.exit is UIManager.clearArrays alone (the probe's redirect logs it)
                self.out.push_str("UIManager.clearArrays\n");
            } else {
                self.called(m, s, "exit");
            }
            Ok(())
        }
        fn render(&mut self, m: &mut GameStateMachine<usize>, s: usize) -> Result<(), String> {
            if s == TOS {
                return TermsOfServiceState::render(self);
            }
            self.called(m, s, "render");
            Ok(())
        }
        fn redirect_state(
            &mut self,
            m: &mut GameStateMachine<usize>,
            s: usize,
        ) -> Result<Option<usize>, String> {
            if s == TOS {
                return Ok(None);
            }
            self.called(m, s, "redirect");
            Ok(self.scripts[s].redirect)
        }
        fn update(
            &mut self,
            m: &mut GameStateMachine<usize>,
            s: usize,
        ) -> Result<StateAction, String> {
            if s == TOS {
                return Ok(self.tos.borrow().update());
            }
            self.called(m, s, "update");
            Ok(self.scripts[s]
                .actions
                .pop_front()
                .unwrap_or(StateAction::Continue))
        }
        fn yield_state(&mut self, m: &mut GameStateMachine<usize>, s: usize) -> Result<(), String> {
            if s != TOS {
                self.called(m, s, "yield");
            }
            Ok(())
        }
        fn reenter(&mut self, m: &mut GameStateMachine<usize>, s: usize) -> Result<(), String> {
            if s != TOS {
                self.called(m, s, "reenter");
            }
            Ok(())
        }
    }

    impl Frame for Host {
        fn start_frame(&mut self) {
            self.out.push_str("Core.StartFrame\n");
        }
        fn end_frame(&mut self) {
            self.out.push_str("Core.EndFrame\n");
        }
        fn start_frame_ui(&mut self) -> bool {
            let ui = !self.no_start_ui;
            let _ = writeln!(self.out, "Core.StartFrameUI {ui}");
            ui
        }
        fn ui_render(&mut self) -> Result<(), String> {
            self.out.push_str("UIManager.render\n");
            Ok(())
        }
        fn end_frame_ui(&mut self) {
            self.out.push_str("Core.EndFrameUI\n");
        }
    }

    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut h = Host::default();
    let mut m = GameStateMachine::<usize>::default();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split(' ').collect();
        let _ = writeln!(h.out, "> {line}");
        let int = |s: &str| s.parse::<i32>().map_err(|e| format!("{line}: {e}"));
        let scripted = |s: &str| handle(s).filter(|&s| s < TOS).ok_or(format!("{line}: id"));
        match f[0] {
            "reset" => {
                m = GameStateMachine::default();
                h = Host {
                    out: std::mem::take(&mut h.out),
                    ..Host::default()
                };
            }
            "add" => m.states.extend(f[1..].iter().filter_map(|s| handle(s))),
            "loop" => m.do_loop = f[1] == "true",
            "loopto" => m.loop_to_state = int(f[1])?,
            "index" => m.state_index = int(f[1])?,
            "act" => {
                let s = scripted(f[1])?;
                for a in &f[2..] {
                    h.scripts[s].actions.push_back(match *a {
                        "Continue" => StateAction::Continue,
                        "Remain" => StateAction::Remain,
                        "Yield" => StateAction::Yield,
                        _ => return Err(format!("{line}: action")),
                    });
                }
            }
            "redirect" => h.scripts[scripted(f[1])?].redirect = handle(f[2]),
            "on" => {
                h.scripts[scripted(f[1])?]
                    .on
                    .insert(f[2].to_string(), handle(f[3]));
            }
            "force" => m.force_next_state(handle(f[1])),
            "update" => {
                let n = if f.len() > 1 { int(f[1])? } else { 1 };
                for _ in 0..n {
                    if let Err(e) = m.update(&mut h) {
                        let _ = writeln!(h.out, "{e}");
                        break;
                    }
                    h.fields(&m);
                }
            }
            "render" => m.render(&mut h)?,
            "lua" => h.lua = f[1..].iter().map(|s| s.to_string()).collect(),
            "fromlua" => h.from_lua(f[1]),
            "ui" => h.no_start_ui = f[1] != "true",
            _ => return Err(format!("{line}: command")),
        }
        h.fields(&m);
    }
    Ok(h.out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("gamestates") if a.len() == 4 => gamestates(Path::new(&a[3])),
        _ => return None,
    })
}
