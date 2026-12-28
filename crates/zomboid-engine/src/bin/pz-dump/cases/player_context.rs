//! Differential partner of PlayerContextProbe.java.
use std::fmt::Write;
use zomboid_engine::zombie::{
    characters::player_context::{
        context_direction_order, context_press_milliseconds, pick_best_contextual_action,
        ContextAction, ContextCandidate, ContextKey,
    },
    iso::iso_directions::{IsoDirections, VALUES},
};

fn f(v: f32) -> String {
    format!("{:x}", v.to_bits())
}
fn b(v: bool) -> u8 {
    u8::from(v)
}

fn direction(
    out: &mut String,
    n: usize,
    dir: IsoDirections,
    x: f32,
    y: f32,
    mask: u32,
    current: bool,
) {
    let order = context_direction_order(x, y, dir, |d| current && (mask & (1 << d.ordinal())) != 0);
    // Java callback supplies an ordinary object that creates no action. The
    // corner is therefore queried whenever the diagonal plan exists.
    let (calls, corner) = match order {
        Some(order) => (
            order
                .front
                .into_iter()
                .chain(order.behind)
                .map(IsoDirections::name)
                .collect::<Vec<_>>(),
            order.corner.is_some(),
        ),
        None => (Vec::new(), false),
    };
    let calls = if calls.is_empty() {
        "-".to_owned()
    } else {
        calls.join(",")
    };
    writeln!(
        out,
        "DIR {n} {} {} {} {mask} {} {calls} {} 0",
        dir.name(),
        f(x),
        f(y),
        b(current),
        b(corner)
    )
    .unwrap();
}

pub fn playercontext() -> Result<String, String> {
    let mut out = String::new();
    let mut n = 0;
    for dir in VALUES {
        for (x, y) in [
            (0.25, 0.125),
            (0.125, 0.75),
            (0.5, 0.5),
            (0.75, 0.875),
            (0.875, 0.25),
        ] {
            direction(&mut out, n, dir, 8280.0 + x, 11670.0 + y, 255, true);
            n += 1;
        }
    }
    use IsoDirections::*;
    for (dir, x, y, mask, current) in [
        (NW, 8280.75, 11670.25, 255 & !(1 << NW.ordinal()), true),
        (NW, 8280.75, 11670.25, 1 << NW.ordinal(), true),
        (
            NE,
            8280.25,
            11670.25,
            (1 << NE.ordinal()) | (1 << E.ordinal()),
            true,
        ),
        (S, 8280.25, 11670.25, 1 << S.ordinal(), true),
        (W, 8280.25, 11670.25, 0, true),
        (E, 8280.25, 11670.25, 255, false),
        (NW, -1.25, -2.75, 255, true),
        (SE, -1.75, -2.25, 255, true),
    ] {
        direction(&mut out, n, dir, x, y, mask, current);
        n += 1;
    }

    for action in ContextAction::ALL {
        let c = ContextCandidate::new(action, false);
        writeln!(
            out,
            "PRIORITY {} {} {}",
            c.action.name(),
            c.priority,
            b(c.behind)
        )
        .unwrap();
    }
    let cases: &[&[i32]] = &[
        &[],
        &[-1, 0],
        &[-2, 1],
        &[0, 0],
        &[90, 0, 100, 1],
        &[100, 1, 100, 0],
        &[100, 0, 100, 1],
        &[100, 0, 100, 0],
        &[100, 1, 100, 1],
        &[90, 0, 100, 0, 100, 1],
        &[0, 1, -1, 0],
        &[-1, 1, 0, 0],
        &[-1, 0, -1, 1],
        &[i32::MAX, 1, i32::MAX, 0],
        &[90, 1, 100, 1, 90, 0, 100, 0],
        &[100, 1, 90, 0],
    ];
    for (n, row) in cases.iter().enumerate() {
        let candidates: Vec<_> = row
            .as_chunks::<2>().0.iter()
            .map(|pair| ContextCandidate {
                action: ContextAction::ToggleDoor,
                priority: pair[0],
                behind: pair[1] != 0,
            })
            .collect();
        let index = pick_best_contextual_action(&candidates).map_or(-1, |i| i as i32);
        writeln!(out, "PICK {n} {index}").unwrap();
    }

    let sequences: &[&[u32]] = &[
        &[6, 7, 7, 14],
        &[7, 7, 7, 7, 7, 6],
        &[7, 7, 15, 15, 6],
        &[7, 3, 7, 6],
        &[7, 2, 6],
        &[7, 5, 6],
        &[7, 23, 6],
        &[7, 39, 6],
        &[15, 14],
        &[7, 7, 7, 7, 7, 7, 14],
    ];
    for (n, sequence) in sequences.iter().enumerate() {
        let mut key = ContextKey::default();
        for (i, &mask) in sequence.iter().enumerate() {
            let fps_multiplier = if n == 9 {
                1.25
            } else if n == 8 {
                30.0
            } else {
                7.5
            };
            let dt = 0.016666668f32 * fps_multiplier;
            let mut action_calls = 0;
            let mut action_time = 0.0;
            let result = key.update(
                mask & 1 != 0,
                dt,
                mask & 2 != 0 && mask & 16 == 0,
                mask & 4 != 0 && mask & 32 == 0,
                |time| {
                    action_calls += 1;
                    action_time = time;
                    mask & 8 != 0
                },
            );
            writeln!(
                out,
                "KEY {n} {i} {mask} {} {} {} {} {action_calls} {} {}",
                f(dt),
                f(key.time_pressed_context),
                b(key.press_context),
                b(result),
                f(action_time),
                context_press_milliseconds(action_time)
            )
            .unwrap();
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playercontext") if a.len() == 3 => playercontext(),
        _ => return None,
    })
}
