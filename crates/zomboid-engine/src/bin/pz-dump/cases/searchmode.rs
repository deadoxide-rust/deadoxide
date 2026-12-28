//! pz-dump searchmode: moved out of pz-dump.rs unchanged (see `route` for the arms).


/// SearchModeProbe's script over zombie.iso.SearchMode (the port), printed the same way. The time delta is
/// GameTime.getTimeDelta() with `multiplier` set and the rest of getMultiplier at its defaults (single player, no
/// sleeping player, fpsMultiplier, multiplierBias, perObjectMultiplier and the slow-motion multiplier 1).
pub fn search_mode() -> Result<String, String> {
    use std::fmt::Write as _;
    use zomboid_engine::zombie::iso::search_mode::{SearchMode, SearchModeFloat};
    const MULTS: [f32; 4] = [1.0, 1.5, 0.25, 3.0];
    fn f(v: f32) -> String {
        format!("{:x}", v.to_bits())
    }
    fn fl(sb: &mut String, name: &str, x: &SearchModeFloat) {
        let _ = write!(
            sb,
            " {name} {} {} {} {} {} {} {}",
            f(x.exterior),
            f(x.target_exterior),
            f(x.interior),
            f(x.target_interior),
            f(x.min),
            f(x.max),
            f(x.stepsize)
        );
    }
    fn dump(sb: &mut String, sm: &SearchMode, step: &str) {
        let _ = writeln!(sb, "STEP {step} fade {}", f(sm.fade_time));
        for (i, p) in sm.plr_modes.iter().enumerate() {
            let _ = write!(
                sb,
                " P{i} {} {} {} {} {} {} {}",
                p.r#override,
                p.override_search_manager,
                p.enabled,
                p.is_shader_enabled(),
                f(p.timer),
                p.do_fade_in,
                p.do_fade_out
            );
            fl(sb, "radius", &p.radius);
            fl(sb, "gradientWidth", &p.gradient_width);
            fl(sb, "blur", &p.blur);
            fl(sb, "desat", &p.desat);
            fl(sb, "darkness", &p.darkness);
            sb.push('\n');
        }
    }
    fn update(sb: &mut String, sm: &mut SearchMode, k: usize) {
        // GameTime.getMultiplier: 1 * multiplier * fpsMultiplier * multiplierBias * perObjectMultiplier * slomo * 0.8F,
        // then getTimeDeltaFromMultiplier: / 0.8F / multiplierBias / 60.0F
        let m = 1.0f32 * MULTS[k % MULTS.len()] * 1.0 * 1.0 * 1.0 * 1.0 * 0.8;
        let delta = m / 0.8 / 1.0 / 60.0;
        let _ = writeln!(sb, "DELTA {}", f(delta));
        sm.update(delta);
    }
    let mut sb = String::new();
    let mut sm = SearchMode::new();
    dump(&mut sb, &sm, "new");
    sm.set_enabled(0, true);
    sm.set_enabled(2, true);
    dump(&mut sb, &sm, "enable 0 2");
    for k in 0..90 {
        update(&mut sb, &mut sm, k);
        dump(&mut sb, &sm, &format!("fadein {k}"));
    }
    sm.fade_time = 0.5;
    sm.set_enabled(0, false);
    sm.set_enabled(2, true);
    for k in 0..50 {
        update(&mut sb, &mut sm, k);
        dump(&mut sb, &sm, &format!("fadeout {k}"));
    }
    sm.plr_modes[1].r#override = true;
    sm.plr_modes[1].override_search_manager = true;
    sm.set_enabled(1, true);
    update(&mut sb, &mut sm, 1);
    dump(&mut sb, &sm, "override 1");
    sm.set_enabled(3, true);
    sm.set_enabled(3, false);
    sm.set_enabled(3, true);
    update(&mut sb, &mut sm, 2);
    dump(&mut sb, &sm, "toggle 3");
    {
        let p = &mut sm.plr_modes[2];
        p.radius.set(10.0, 3.5, -2.0, 7.25);
        p.blur.set_all(0.3);
        p.darkness.set_targets(0.9, 0.1);
        p.desat.exterior = 0.123;
        p.desat.target_interior = 0.456;
    }
    dump(&mut sb, &sm, "set 2");
    for _ in 0..400 {
        sm.plr_modes[2].radius.equalise();
        sm.plr_modes[2].darkness.equalise();
    }
    dump(&mut sb, &sm, "equalise 2");
    sm.plr_modes[2].radius.update(0.37);
    sm.plr_modes[2].gradient_width.reset();
    sm.plr_modes[2].blur.reset_all();
    dump(&mut sb, &sm, "update reset 2");
    let sm = SearchMode::new();
    dump(&mut sb, &sm, "reset");
    Ok(sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("searchmode") if a.len() == 3 => search_mode(),
        _ => return None,
    })
}
