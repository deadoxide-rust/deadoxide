//! pz-dump msstate: moved out of pz-dump.rs unchanged (see `route` for the arms).

/// `pz-dump msstate <game>`: MainScreenStateProbe's runs over zombie::game_states::main_screen_state (the
/// constructor, enter, then update per frame, with the probe's scripted element changes), printed in its format.
pub fn msstate() -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::game_states::game_state_machine::StateAction;
    use zomboid_engine::zombie::game_states::main_screen_state::{MainScreenState, ScreenElement};
    fn line(out: &mut String, r: usize, fr: i32, act: Option<StateAction>, s: &MainScreenState) {
        let _ = write!(
            out,
            "{r} {fr} {} {:x} {:x} {:x} {:x} {:x} {} {} {} {} {} {} {}",
            act.map_or("-", |a| a.name()),
            s.total_scale.to_bits(),
            s.alpha.to_bits(),
            s.alpha_step.to_bits(),
            s.target_alpha.to_bits(),
            s.fade_alpha.to_bits(),
            s.restart_debounce_click_timer,
            s.last_w,
            s.last_h,
            s.show_logo,
            s.should_show_logo(),
            s.logo.map_or(-1, |i| i as i64),
            s.elements.len()
        );
        for e in &s.elements {
            let _ = write!(
                out,
                " | {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {:x} {} {} {} {} {}",
                e.alpha.to_bits(),
                e.alpha_step.to_bits(),
                e.sx.to_bits(),
                e.sy.to_bits(),
                e.target_alpha.to_bits(),
                e.x.to_bits(),
                e.x_vel.to_bits(),
                e.x_vel_o.to_bits(),
                e.y.to_bits(),
                e.y_vel.to_bits(),
                e.y_vel_o.to_bits(),
                e.jump_back,
                e.ticks_till_target_alpha,
                e.x_count,
                e.tex_width,
                e.tex_height
            );
        }
        out.push('\n');
    }
    // screen w, screen h, logo w, logo h, updates, script: MainScreenStateProbe.RUNS
    let runs: [(i32, i32, i32, i32, i32, i32); 7] = [
        (1920, 1080, 1024, 512, 40, 0),
        (1280, 720, 1024, 512, 40, 0),
        (2560, 1440, 1024, 512, 40, 0),
        (1366, 767, 1023, 511, 40, 0),
        (1920, 1080, 1024, 512, 160, 1),
        (1600, 900, 777, 333, 60, 2),
        (1281, 721, 3, 5, 120, 3),
    ];
    let mut out = String::new();
    // MainScreenState.totalScale is a static: a new state starts with the value the last one left
    let mut total_scale = 1.0f32;
    for (r, &(w, h, lw, lh, n, script)) in runs.iter().enumerate() {
        let (mut off_w, mut off_h) = (w, h);
        let mut s = MainScreenState {
            total_scale,
            ..Default::default()
        };
        line(&mut out, r, -2, None, &s);
        // the probe's machine memory is not an input here (it asserts the option itself)
        s.enter(off_w, off_h, lw, lh);
        line(&mut out, r, -1, None, &s);
        let ts = s.total_scale;
        match script {
            1 => {
                let mut e = ScreenElement::new(300, 200, 100, 900, -7.3, 0.25, 3, ts);
                e.ticks_till_target_alpha = 5;
                e.alpha_step = 0.07;
                s.elements.push(e);
                let mut e2 = ScreenElement::new(64, 32, -20, 10, 2.5, -0.75, 1, ts);
                e2.jump_back = false;
                e2.ticks_till_target_alpha = 0;
                s.elements.push(e2);
            }
            2 => {
                let mut e = ScreenElement::new(17, 9, 5, 7, -1.9, 0.0, 2, ts);
                e.alpha = 1.0;
                e.target_alpha = 0.0;
                e.ticks_till_target_alpha = 25;
                e.alpha_step = 0.15;
                s.elements.push(e);
            }
            3 => {
                let mut e = ScreenElement::new(3, 5, 0, 0, -0.33, 0.1, 4, ts);
                e.ticks_till_target_alpha = -3;
                s.elements.push(e);
            }
            _ => {}
        }
        for fr in 0..n {
            if script == 1 && fr == 40 {
                let e = &mut s.elements[1];
                e.ticks_till_target_alpha = 50;
                e.target_alpha = 0.0;
            }
            if script == 1 && fr == 70 {
                s.elements[0].target_alpha = 0.0;
            }
            if script == 1 && fr == 100 {
                let ts = s.total_scale;
                s.elements[2].set_y(333.5, ts);
            }
            if script == 2 && fr == 10 {
                (off_w, off_h) = (800, 600);
            }
            if script == 2 && fr == 20 {
                let ts = s.total_scale;
                s.elements[0].set_y(-12.25, ts);
            }
            if script == 2 && fr == 30 {
                s.total_scale = 0.37;
            }
            if script == 3 && fr == 50 {
                s.elements[1].alpha = 2.5;
            }
            let act = s.update(off_w, off_h, || {});
            line(&mut out, r, fr, Some(act), &s);
        }
        total_scale = s.total_scale;
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("msstate") if a.len() == 3 => msstate(),
        _ => return None,
    })
}
