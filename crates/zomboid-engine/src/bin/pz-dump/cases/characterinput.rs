//! pz-dump characterinput: CharacterInputProbe on the port (zombie::characters::character_input).
use std::fmt::Write;
use zomboid_engine::zombie::characters::character_input::{CharacterInput, InputKeys};

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1).map(String::as_str) == Some("characterinput")).then(|| {
        let mut out = String::new();
        for mode in 0..10 {
            let (mut input, mut seed, mut now) = (CharacterInput::default(), 77i32 + mode, 1000i64);
            let mut rnd = |n: u32| {
                seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                ((seed as u32) >> 16) % n
            };
            let (mut aim, mut run, mut sprint) = (false, false, false);
            for frame in 0..160 {
                aim ^= rnd(5) == 0;
                run ^= rnd(4) == 0;
                sprint ^= rnd(6) == 0;
                let climbing = rnd(25) == 0;
                let late = rnd(16) == 0;
                let bump_fall = rnd(20) == 0;
                now += if late { 450 } else { 1 };
                input.update(
                    now,
                    &InputKeys {
                        aim,
                        aim_is_mouse: aim && mode >= 5,
                        run,
                        sprint,
                        toggle_to_aim: matches!(mode % 5, 1 | 4),
                        toggle_to_run: matches!(mode % 5, 2 | 4),
                        toggle_to_sprint: mode % 5 == 2,
                        double_tap_to_sprint: mode % 5 >= 3,
                        climbing,
                        bump_fall,
                    },
                );
                let (a, r, s) = (input.aiming, input.running, input.sprinting);
                let _ = writeln!(
                    out,
                    "{mode} {frame} keys {aim} {run} {sprint} {climbing} {late} -> aim {a} run {r} sprint {s}"
                );
            }
        }
        Ok(out)
    })
}
