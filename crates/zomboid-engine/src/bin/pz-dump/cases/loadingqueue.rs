//! pz-dump loadingqueue: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// `pz-dump loadingqueue <game> <cases>`: LoadingQueueProbe's commands over
/// zombie::game_states::loading_queue_state, its host logging every call.
pub fn loadingqueue(cases: &Path) -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::game_states::loading_queue_state::{
        LoadingQueueHost, LoadingQueueRedirect, LoadingQueueState,
    };
    use zomboid_engine::zombie::game_states::terms_of_service_state::Frame;

    #[derive(Default)]
    struct Host {
        out: String,
        client: bool,
        connection: bool,
        connected: bool,
        pad_down: bool,
        esc: bool,
        send_throws: bool,
    }
    impl Host {
        fn log(&mut self, line: &str) {
            self.out.push_str(line);
            self.out.push('\n');
        }
    }
    impl Frame for Host {
        fn start_frame(&mut self) {
            self.log("StartFrame");
        }
        fn end_frame(&mut self) {
            self.log("EndFrame");
        }
        fn start_frame_ui(&mut self) -> bool {
            self.log("StartFrameUI");
            true
        }
        fn ui_render(&mut self) -> Result<(), String> {
            self.log("UIManager.render");
            Ok(())
        }
        fn end_frame_ui(&mut self) {
            self.log("EndFrameUI");
        }
    }
    impl LoadingQueueHost for Host {
        type ServerInformation = String;
        fn client(&self) -> bool {
            self.client
        }
        fn set_client(&mut self, client: bool) {
            self.client = client;
        }
        fn has_connection(&self) -> bool {
            self.connection
        }
        fn clear_connection(&mut self) {
            self.connection = false;
        }
        fn connected(&self) -> bool {
            self.connected
        }
        fn set_connected(&mut self, connected: bool) {
            self.connected = connected;
        }
        fn send_login_queue_request(&mut self) -> Result<(), String> {
            self.log("send");
            if self.send_throws {
                Err("no queue".into())
            } else {
                Ok(())
            }
        }
        fn force_disconnect(&mut self, reason: &str) {
            self.log(&format!("disconnect {reason}"));
        }
        fn process_connections(&mut self) {
            self.log("process");
        }
        fn joypad_a_pressed(&self) -> bool {
            self.pad_down
        }
        fn key_down_raw(&self, key: i32) -> bool {
            self.esc && key == 1
        }
        fn set_music_state(&mut self, state: &str) {
            self.log(&format!("music {state}"));
        }
        fn warn(&mut self, message: &str) {
            self.log(&format!("warn {message}"));
        }
        fn print_exception(&mut self, error: &str) {
            self.log(&format!("exception {error}"));
        }
        fn render_black_screen(&mut self) {
            self.log("renderi null 0 0 1280 720 0.0 0.0 0.0 1.0");
        }
        fn render_background(&mut self) {
            self.log("renderBackground");
        }
        fn active_mods_render_ui(&mut self) {
            self.log("ActiveMods.renderUI");
        }
        fn queue_ui_render(&mut self) {
            self.log("ui.render");
        }
        fn queue_ui_set_place(&mut self, place: i32) {
            self.log(&format!("ui.setPlaceInQueue {place}"));
        }
        fn queue_ui_set_server_information(&mut self, information: String) {
            self.log(&format!("ui.setServerInformation {{{information}}}"));
        }
    }

    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut h = Host::default();
    let mut s = LoadingQueueState::default();
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split(' ').collect();
        let _ = writeln!(h.out, "> {line}");
        let on = f.get(1) == Some(&"true");
        match f[0] {
            "reset" => {
                s = LoadingQueueState::default();
                h = Host {
                    out: std::mem::take(&mut h.out),
                    ..Default::default()
                };
            }
            "client" => h.client = on,
            "connection" => h.connection = on,
            "connected" => h.connected = on,
            "pad" => h.pad_down = f[1] == "down",
            "esc" => h.esc = on,
            "send" => h.send_throws = f[1] == "throw",
            "enter" => s.enter(&mut h),
            "update" => {
                let action = s.update(&mut h);
                h.log(&format!("action {}", action.name()));
            }
            "render" => s.render(&mut h)?,
            "redirect" => {
                let name = match s.redirect_state() {
                    LoadingQueueRedirect::MainScreen => "MainScreenState",
                    LoadingQueueRedirect::GameLoading => "GameLoadingState",
                };
                h.log(&format!("redirect zombie.gameStates.{name}"));
            }
            "immediate" => s.on_connection_immediate(),
            "place" => {
                let place = f[1].parse().map_err(|e| format!("{line}: {e}"))?;
                s.on_place_in_queue(&mut h, place, f[2].to_string());
            }
            _ => return Err(format!("unknown command: {line}")),
        }
        let _ = writeln!(
            h.out,
            "= {} {} {} {} {} {} {}",
            s.cancel,
            s.done,
            s.place_in_queue,
            s.a_button_down,
            h.client,
            h.connection,
            h.connected
        );
    }
    Ok(h.out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("loadingqueue") if a.len() == 4 => loadingqueue(Path::new(&a[3])),
        _ => return None,
    })
}
