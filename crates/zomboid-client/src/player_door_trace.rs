//! Exact authored-door context and worker acknowledgement diagnostics.
use crate::desktop_player::DesktopPlayer;
use anyhow::{anyhow, ensure, Result};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
use zomboid_engine::zombie::iso::{
    iso_directions::IsoDirections as D, iso_grid_square::GetSquare, iso_object::ObjectKind,
};
use zomboid_scene::{
    async_stream::{AsyncWorldStreamer, Completion},
    scene::{self, DoorOutcome, DoorTarget, Mover, Scene, WindowTarget},
    sim::Player,
};

fn player(root: &Path, scene: &Scene, p: (i32, i32, i32), dir: D) -> Result<DesktopPlayer> {
    let mut player = DesktopPlayer::new(
        root,
        scene,
        Player {
            x: p.0 as f32 + 0.5,
            y: p.1 as f32 + 0.5,
            z: p.2,
        },
        None,
    )
    .map_err(anyhow::Error::msg)?;
    player
        .controller
        .player
        .base
        .set_forward_iso_direction(dir)
        .map_err(anyhow::Error::msg)?;
    Ok(player)
}

fn press(player: &mut DesktopPlayer, scene: &Scene) -> Result<Option<DoorTarget>> {
    ensure!(player
        .update_context_key_target(scene, true, true)
        .map_err(anyhow::Error::msg)?
        .is_none());
    player
        .update_context_key_target(scene, false, true)
        .map_err(anyhow::Error::msg)
}

fn state(scene: &Scene, p: (i32, i32, i32), index: usize, open: bool) -> Result<()> {
    let st = scene
        .state
        .as_ref()
        .ok_or_else(|| anyhow!("missing world"))?;
    let o = st
        .get_grid_square(p.0, p.1, p.2)
        .ok_or_else(|| anyhow!("missing door square"))?
        .objects
        .get(index)
        .ok_or_else(|| anyhow!("missing door"))?;
    let ObjectKind::IsoDoor(d) = &o.kind else {
        anyhow::bail!("door replaced")
    };
    ensure!(d.open == open, "{p:?} open mismatch");
    ensure!(
        o.sprite == if open { d.open_sprite } else { d.closed_sprite },
        "{p:?} sprite mismatch"
    );
    if open {
        ensure!(!d.locked && !d.locked_by_key, "opened door still locked");
    }
    Ok(())
}

fn target(
    player: &mut DesktopPlayer,
    scene: &Scene,
    p: (i32, i32, i32),
    index: usize,
    outcome: DoorOutcome,
) -> Result<DoorTarget> {
    let t = press(player, scene)?.ok_or_else(|| anyhow!("E did not select door {p:?} #{index}"))?;
    ensure!(
        (t.square, t.object_index, t.outcome) == (p, index, outcome),
        "unexpected E target: {t:?}"
    );
    Ok(t)
}

fn closing_actor(
    root: &Path,
    scene: &Scene,
    p: (i32, i32, i32),
    index: usize,
    other: (i32, i32, i32),
) -> Result<DesktopPlayer> {
    for at in [p, other] {
        let pos = Mover {
            x: at.0 as f32 + 0.5,
            y: at.1 as f32 + 0.5,
            z: at.2 as f32,
        };
        for dir in [D::N, D::S, D::W, D::E] {
            if scene.player_door_context(pos, dir).is_ok_and(|t| {
                t.is_some_and(|t| {
                    t.square == p
                        && t.object_index == index
                        && t.open
                        && t.outcome == DoorOutcome::Toggle
                })
            }) {
                return player(root, scene, at, dir);
            }
        }
    }
    Err(anyhow!("no contextual close approach {p:?} #{index}"))
}

fn wait_door(
    worker: &mut AsyncWorldStreamer,
    scene: &mut Scene,
    wanted: DoorTarget,
) -> Result<Result<bool, String>> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        for completion in worker.poll() {
            match completion {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::DoorResult { target, result } => {
                    ensure!(target == wanted, "unexpected door acknowledgement");
                    return Ok(result);
                }
                Completion::WindowResult { .. }
                | Completion::DoorMetalResult { .. }
                | Completion::HotSaved
                | Completion::ThumpResult { .. } => {
                    return Err(anyhow!("unexpected window/metal/thump acknowledgement"))
                }
                Completion::Failed(e) => return Err(anyhow!(e)),
            }
        }
        ensure!(Instant::now() < deadline, "door acknowledgement timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn run(root: &Path) -> Result<()> {
    for (center, radius, cases) in [
        (
            (8284.5, 11658.5),
            6,
            vec![
                ((8287, 11660, 0), 3, D::N, false),
                ((8251, 11670, 0), 3, D::W, true),
            ],
        ),
        (
            (8139.5, 11664.5),
            2,
            vec![
                ((8136, 11670, 0), 2, D::N, true),
                ((8135, 11670, 0), 3, D::N, true),
            ],
        ),
    ] {
        let mut scene = scene::load_streaming(root, None, center.0, center.1, radius, false)?;
        for (p, index, dir, exterior) in cases {
            let other = (p.0 + dir.dx(), p.1 + dir.dy(), p.2);
            state(&scene, p, index, false)?;
            if exterior {
                let mut actor = player(root, &scene, p, dir)?;
                let denied = target(&mut actor, &scene, p, index, DoorOutcome::Locked)?;
                ensure!(!scene.toggle_door(denied).map_err(anyhow::Error::msg)?);
                state(&scene, p, index, false)?;
            }
            let mut actor = player(root, &scene, other, dir.rot180())?;
            let t = target(&mut actor, &scene, p, index, DoorOutcome::Toggle)?;
            ensure!(scene.toggle_door(t).map_err(anyhow::Error::msg)?);
            state(&scene, p, index, true)?;
            let mut actor = closing_actor(root, &scene, p, index, other)?;
            let t = target(&mut actor, &scene, p, index, DoorOutcome::Toggle)?;
            ensure!(t.open && scene.toggle_door(t).map_err(anyhow::Error::msg)?);
            state(&scene, p, index, false)?;
            println!("DOOR CONTEXT OK {p:?} #{index} open/close, exterior lock tested={exterior}");
        }
    }
    let p = (8136, 11670, 0);
    let other = (8136, 11669, 0);
    let index = 2;
    let mut scene = scene::load_streaming(root, None, 8139.5, 11664.5, 2, false)?;
    let mut worker = AsyncWorldStreamer::spawn(root.to_owned(), None, (8139.5, 11664.5), 2, false)
        .map_err(anyhow::Error::msg)?;
    let mut outside = player(root, &scene, p, D::N)?;
    let denied = target(&mut outside, &scene, p, index, DoorOutcome::Locked)?;
    worker
        .toggle_door_target(denied)
        .map_err(anyhow::Error::msg)?;
    outside.await_door_mutation(denied);
    ensure!(
        press(&mut outside, &scene)?.is_none(),
        "pending request repeated"
    );
    ensure!(!wait_door(&mut worker, &mut scene, denied)?.map_err(anyhow::Error::msg)?);
    outside.complete_door_mutation(denied);
    state(&scene, p, index, false)?;
    let mut inside = player(root, &scene, other, D::S)?;
    let open = target(&mut inside, &scene, p, index, DoorOutcome::Toggle)?;
    worker
        .toggle_door_target(open)
        .map_err(anyhow::Error::msg)?;
    inside.await_door_mutation(open);
    ensure!(scene.test_collide_adjacent(other, 0, 1, 0));
    ensure!(wait_door(&mut worker, &mut scene, open)?.map_err(anyhow::Error::msg)?);
    inside.complete_door_mutation(open);
    state(&scene, p, index, true)?;
    ensure!(!scene.test_collide_adjacent(other, 0, 1, 0));
    // A duplicated stale request must be rejected without terminating the worker.
    worker
        .toggle_door_target(open)
        .map_err(anyhow::Error::msg)?;
    ensure!(wait_door(&mut worker, &mut scene, open)?.is_err());
    let mut actor = closing_actor(root, &scene, p, index, other)?;
    let close = target(&mut actor, &scene, p, index, DoorOutcome::Toggle)?;
    worker
        .toggle_door_target(close)
        .map_err(anyhow::Error::msg)?;
    ensure!(wait_door(&mut worker, &mut scene, close)?.map_err(anyhow::Error::msg)?);
    state(&scene, p, index, false)?;
    ensure!(scene.test_collide_adjacent(other, 0, 1, 0));
    println!("DOOR TRACE OK (async denial, pending gate, open, stale rejection, close)");
    drop(actor);
    drop(inside);
    drop(outside);
    drop(worker);
    drop(scene);
    grouped_doors(root)?;
    Ok(())
}

/// Real multi-section fixtures, observed through the foreground scene after
/// FIFO worker mutation and after the entire edited group is parked/reloaded.
fn grouped_doors(root: &Path) -> Result<()> {
    type Section = ((i32, i32, i32), i32);
    fn check(scene: &Scene, parts: &[Section], family: &str, open: bool) -> Result<()> {
        let st = scene
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing group scene"))?;
        for &(p, tile) in parts {
            let name = format!("{family}_{tile}");
            let sq = st
                .get_grid_square(p.0, p.1, p.2)
                .ok_or_else(|| anyhow!("group square absent {p:?}"))?;
            ensure!(sq.objects.iter().any(|o|o.sprite.is_some_and(|s|st.world.sprites.sprite(s).name.as_deref()==Some(name.as_str()))
                && matches!(&o.kind,ObjectKind::IsoDoor(d) if d.open==open && (!open||(!d.locked&&!d.locked_by_key)))),
                "missing actual group section {name} {p:?} open={open}");
            ensure!(
                scene.atlas.sprites.contains_key(&name),
                "group sprite not prefetched {name}"
            );
        }
        Ok(())
    }
    fn wait_window_chunks(
        worker: &mut AsyncWorldStreamer,
        scene: &mut Scene,
        parts: &[Section],
        resident: bool,
    ) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            for c in worker.poll() {
                match c {
                    Completion::Prepared(s) => {
                        scene.accept_stream_snapshot(s)?;
                    }
                    Completion::Failed(e) => return Err(anyhow!(e)),
                    _ => return Err(anyhow!("unexpected mutation during group streaming")),
                }
            }
            if parts.iter().all(|&(p, _)| {
                scene.stream_chunk_resident(p.0.div_euclid(8), p.1.div_euclid(8)) == resident
            }) {
                return Ok(());
            }
            ensure!(
                Instant::now() < deadline,
                "group streaming timeout, resident={resident}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    for (center, p, dir, family, closed, opened) in [
        (
            (8336.5, 11551.5),
            (8335, 11551, 0),
            D::N,
            "fixtures_doors_fences_01",
            vec![
                ((8335, 11551, 0), 66),
                ((8336, 11551, 0), 67),
                ((8337, 11551, 0), 74),
                ((8338, 11551, 0), 75),
            ],
            vec![
                ((8335, 11551, 0), 71),
                ((8335, 11552, 0), 70),
                ((8338, 11552, 0), 78),
                ((8338, 11551, 0), 79),
            ],
        ),
        (
            (8293.5, 11714.5),
            (8293, 11714, 0),
            D::W,
            "walls_garage_02",
            vec![
                ((8293, 11716, 0), 48),
                ((8293, 11715, 0), 49),
                ((8293, 11714, 0), 49),
                ((8293, 11713, 0), 50),
            ],
            vec![
                ((8293, 11716, 0), 56),
                ((8293, 11715, 0), 57),
                ((8293, 11714, 0), 57),
                ((8293, 11713, 0), 58),
            ],
        ),
    ] {
        let radius = 2;
        let mut scene = scene::load_streaming(root, None, center.0, center.1, radius, false)?;
        check(&scene, &closed, family, false)?;
        // Search only the actual authored selected section and both sides,
        // using the same DesktopPlayer E dispatch as the ordinary trace.
        let st = scene.state.as_ref().unwrap();
        let selected_name = format!("{family}_{}", closed.iter().find(|s| s.0 == p).unwrap().1);
        let index = st
            .get_grid_square(p.0, p.1, p.2)
            .unwrap()
            .objects
            .iter()
            .position(|o| {
                o.sprite.is_some_and(|s| {
                    st.world.sprites.sprite(s).name.as_deref() == Some(selected_name.as_str())
                })
            })
            .ok_or_else(|| anyhow!("selected group section missing"))?;
        let other = (p.0 + dir.dx(), p.1 + dir.dy(), p.2);
        let mut worker = AsyncWorldStreamer::spawn(root.to_owned(), None, center, radius, false)
            .map_err(anyhow::Error::msg)?;
        let mut actor = None;
        for (at, face) in [(p, dir), (other, dir.rot180())] {
            let mut a = player(root, &scene, at, face)?;
            if let Some(t) = press(&mut a, &scene)? {
                if (t.square, t.object_index, t.outcome) == (p, index, DoorOutcome::Toggle) {
                    actor = Some((a, t));
                    break;
                }
            }
        }
        let (mut actor, open) =
            actor.ok_or_else(|| anyhow!("no original contextual group open {family}"))?;
        worker
            .toggle_door_target(open)
            .map_err(anyhow::Error::msg)?;
        actor.await_door_mutation(open);
        check(&scene, &closed, family, false)?;
        ensure!(wait_door(&mut worker, &mut scene, open)?.map_err(anyhow::Error::msg)?);
        actor.complete_door_mutation(open);
        check(&scene, &opened, family, true)?;
        worker
            .toggle_door_target(open)
            .map_err(anyhow::Error::msg)?;
        ensure!(
            wait_door(&mut worker, &mut scene, open)?.is_err(),
            "stale group request accepted"
        );
        worker
            .request(center.0 + 64.0, center.1)
            .map_err(anyhow::Error::msg)?;
        wait_window_chunks(&mut worker, &mut scene, &opened, false)?;
        worker
            .request(center.0, center.1)
            .map_err(anyhow::Error::msg)?;
        wait_window_chunks(&mut worker, &mut scene, &opened, true)?;
        check(&scene, &opened, family, true)?;
        let mut actor = closing_actor(root, &scene, p, index, other)?;
        let close = target(&mut actor, &scene, p, index, DoorOutcome::Toggle)?;
        ensure!(close.open);
        worker
            .toggle_door_target(close)
            .map_err(anyhow::Error::msg)?;
        ensure!(wait_door(&mut worker, &mut scene, close)?.map_err(anyhow::Error::msg)?);
        check(&scene, &closed, family, false)?;
        println!("GROUP DOOR TRACE OK {family} (all four sections, FIFO, stale rejection, unload/reload, close)");
    }
    Ok(())
}

fn wait_window(
    worker: &mut AsyncWorldStreamer,
    scene: &mut Scene,
    wanted: WindowTarget,
    mutation: M,
) -> Result<Result<(), String>> {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        for completion in worker.poll() {
            match completion {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::WindowResult {
                    target,
                    mutation: m,
                    result,
                } => {
                    ensure!(
                        target == wanted && m == mutation,
                        "unexpected window acknowledgement"
                    );
                    return Ok(result);
                }
                Completion::DoorResult { .. }
                | Completion::DoorMetalResult { .. }
                | Completion::HotSaved
                | Completion::ThumpResult { .. } => {
                    return Err(anyhow!("unexpected door/thump acknowledgement"))
                }
                Completion::Failed(e) => return Err(anyhow!(e)),
            }
        }
        ensure!(Instant::now() < deadline, "window acknowledgement timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn window_action(
    actor: &mut DesktopPlayer,
    scene: &mut Scene,
    mut worker: Option<&mut AsyncWorldStreamer>,
    expect: Option<M>,
) -> Result<()> {
    let mut event = None;
    let mut fail_clip = false;
    ensure!(
        actor.controller.window_action_pending_or_active(),
        "window action not requested"
    );
    for _ in 0..300 {
        actor
            .tick(scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        fail_clip |= actor
            .controller
            .active_root_animations()
            .iter()
            .any(|n| n == "Bob_WindowStruggle_Fail");
        ensure!(
            actor.controller.collision_ignore_span().is_none(),
            "stationary window action ignored collision"
        );
        if let Some((target, m)) = actor.take_window_mutation().map_err(anyhow::Error::msg)? {
            ensure!(event.is_none(), "duplicate window event");
            // The glass variant is chosen by the original controller's RNG.
            ensure!(
                Some(m) == expect
                    || matches!((m, expect), (M::Smash { .. }, Some(M::Smash { .. }))),
                "unexpected window event {m:?}"
            );
            if let Some(worker) = worker.as_deref_mut() {
                worker
                    .mutate_window(target, m)
                    .map_err(anyhow::Error::msg)?;
                actor.await_window_mutation(target, m);
                let result = wait_window(worker, scene, target, m)?;
                actor
                    .complete_window_mutation(scene, None, target, m, result)
                    .map_err(anyhow::Error::msg)?;
            } else {
                scene.mutate_window(target, m).map_err(anyhow::Error::msg)?;
                actor
                    .complete_window_materials(scene, None)
                    .map_err(anyhow::Error::msg)?;
            }
            ensure!(target
                .mutation_observed(m, scene.observe_window(target).map_err(anyhow::Error::msg)?));
            event = Some(m);
        }
        if !actor.controller.window_action_pending_or_active() {
            break;
        }
    }
    ensure!(
        !actor.window_action_busy(),
        "window action did not complete"
    );
    ensure!(
        event.is_some() == expect.is_some(),
        "window mutation missing/unexpected"
    );
    if expect.is_none() {
        ensure!(fail_clip, "fixed window did not use original failure clip");
    }
    Ok(())
}

/// Drive the actual desktop controller and scene collision resolver, rather
/// than supplying the controller's desired position as the resolved one.
fn counter_climb(
    actor: &mut DesktopPlayer,
    scene: &Scene,
    t: WindowTarget,
    landing: (i32, i32, i32),
    menu: bool,
) -> Result<()> {
    use crate::desktop_player::WindowMenuAction as A;
    let start = t.span.0;
    ensure!(
        scene.window_climb_span(t).is_err(),
        "ordinary adjacent landing unexpectedly admitted"
    );
    ensure!(
        scene
            .window_climb_positioning(t)
            .map_err(anyhow::Error::msg)?
            == ((start, landing), true),
        "counter positioning differs from WindowPositionProbe"
    );
    if menu {
        ensure!(actor
            .request_window_menu_action(scene, t, A::Climb)
            .map_err(anyhow::Error::msg)?
            .is_none());
    } else {
        // The real E context handler dispatches the long press while held.
        for _ in 0..120 {
            ensure!(actor
                .update_context_key_target(scene, true, true)
                .map_err(anyhow::Error::msg)?
                .is_none());
            if actor.controller.window_action_pending_or_active() {
                break;
            }
        }
        ensure!(actor
            .update_context_key_target(scene, false, true)
            .map_err(anyhow::Error::msg)?
            .is_none());
    }
    ensure!(
        actor.controller.window_action_pending_or_active(),
        "counter climb not requested"
    );
    ensure!(
        actor.controller.collision_ignore_span().is_none(),
        "collision disabled before climb state"
    );
    let (mut start_clip, mut loop_clip, mut end_clip, mut active_span, mut crossed) =
        (false, false, false, false, false);
    for _ in 0..600 {
        actor
            .tick(scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        let clips = actor.controller.active_root_animations();
        start_clip |= clips.iter().any(|n| n == "Bob_ClimbWindowStart");
        loop_clip |= clips.iter().any(|n| n == "Bob_ClimbWindowObs_Loop");
        end_clip |= clips.iter().any(|n| n == "Bob_ClimbWindowObs_End");
        if let Some(span) = actor.controller.collision_ignore_span() {
            ensure!(
                span == (start, landing),
                "incorrect active counter collision span {span:?}"
            );
            active_span = true;
        }
        if actor.controller.player.current_square == Some(t.span.1) {
            crossed = true;
        }
        ensure!(
            actor
                .take_window_mutation()
                .map_err(anyhow::Error::msg)?
                .is_none(),
            "traversal unexpectedly mutated window"
        );
        if !actor.controller.window_action_pending_or_active() {
            break;
        }
    }
    ensure!(start_clip&&loop_clip&&end_clip&&active_span&&crossed,"counter events missing: start={start_clip} loop={loop_clip} end={end_clip} span={active_span} crossed={crossed}");
    ensure!(
        !actor.window_action_busy(),
        "counter climb did not complete"
    );
    ensure!(
        actor.controller.player.current_square == Some(landing),
        "counter landed at {:?}, expected {landing:?}",
        actor.controller.player.current_square
    );
    ensure!(
        actor.controller.collision_ignore_span().is_none()
            && !actor.controller.player.ignore_movement,
        "counter collision or input gate persisted"
    );
    println!(
        "COUNTER WINDOW TRACE OK {:?} -> {landing:?} via {} (start/loop/end, exact span, landing)",
        t.square,
        if menu { "menu" } else { "held E" }
    );
    Ok(())
}

pub fn run_windows(root: &Path) -> Result<()> {
    use crate::desktop_player::WindowMenuAction as A;
    let mut scene = scene::load_streaming(root, None, 8285.5, 11696.5, 4, false)?;
    for (start, dir, owner, index, landing) in [
        (
            (8278, 11696, 0),
            D::N,
            (8278, 11696, 0),
            2,
            (8278, 11693, 0),
        ),
        (
            (8302, 11687, 0),
            D::S,
            (8302, 11688, 0),
            2,
            (8302, 11689, 0),
        ),
    ] {
        // Isolate the original unlocked opening branch, as in the Java probe;
        // the ordinary locked-animation regression covers independent RNG.
        let st = scene.state.as_mut().unwrap();
        let sq = st
            .chunks
            .iter_mut()
            .find(|c| c.wx == owner.0 / 8 && c.wy == owner.1 / 8)
            .unwrap()
            .get_grid_square_mut(owner.0 % 8, owner.1 % 8, owner.2)
            .unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[index].kind else {
            anyhow::bail!("window replaced")
        };
        w.locked = false;
        let mut actor = player(root, &scene, start, dir)?;
        let initial = scene
            .player_window_context(actor.position(), dir)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow!("window absent"))?;
        ensure!((initial.square, initial.object_index) == (owner, index));
        for open in [true, false] {
            ensure!(press(&mut actor, &scene)?.is_none());
            window_action(&mut actor, &mut scene, None, Some(M::Toggle { open }))?;
            let current = scene.observe_window(initial).map_err(anyhow::Error::msg)?;
            ensure!(current.open == open && scene.window_climb_span(current).is_err());
        }
        println!("WINDOW STATIONARY CONTEXT OK {owner:?} #{index}");
        ensure!(press(&mut actor, &scene)?.is_none());
        window_action(&mut actor, &mut scene, None, Some(M::Toggle { open: true }))?;
        let opened = scene.observe_window(initial).map_err(anyhow::Error::msg)?;
        for menu in [false, true] {
            let mut climber = player(root, &scene, start, dir)?;
            counter_climb(&mut climber, &scene, opened, landing, menu)?;
        }
    }
    drop(scene);
    let mut scene = scene::load_streaming(root, None, 8139.5, 11664.5, 2, false)?;
    let mut worker = AsyncWorldStreamer::spawn(root.to_owned(), None, (8139.5, 11664.5), 2, false)
        .map_err(anyhow::Error::msg)?;
    let mut actor = player(root, &scene, (8139, 11664, 0), D::W)?;
    let initial = scene
        .player_window_context(actor.position(), D::W)
        .map_err(anyhow::Error::msg)?
        .ok_or_else(|| anyhow!("fixed window absent"))?;
    ensure!(
        (initial.square, initial.object_index) == ((8139, 11664, 0), 2)
            && initial.perma_locked
            && !initial.open
    );
    ensure!(press(&mut actor, &scene)?.is_none());
    ensure!(actor.take_context_feedback() == Some("Window permanently locked"));
    window_action(&mut actor, &mut scene, None, None)?;
    ensure!(scene.observe_window(initial).map_err(anyhow::Error::msg)? == initial);
    // A direct illegal toggle is a normal rejected worker mutation. Its
    // acknowledgement must not terminate the following real smash action.
    worker
        .mutate_window(initial, M::Toggle { open: true })
        .map_err(anyhow::Error::msg)?;
    actor.await_window_mutation(initial, M::Toggle { open: true });
    let denied = wait_window(&mut worker, &mut scene, initial, M::Toggle { open: true })?;
    ensure!(denied.is_err());
    ensure!(actor
        .complete_window_mutation(&scene, None, initial, M::Toggle { open: true }, denied)
        .is_err());
    ensure!(!actor.window_action_busy());
    for (action, expect) in [
        (A::Smash, M::Smash { floor_glass: None }),
        (A::RemoveGlass, M::RemoveGlass),
    ] {
        let t = scene.observe_window(initial).map_err(anyhow::Error::msg)?;
        ensure!(actor
            .request_window_menu_action(&scene, t, action)
            .map_err(anyhow::Error::msg)?
            .is_none());
        window_action(&mut actor, &mut scene, Some(&mut worker), Some(expect))?;
    }
    let cleared = scene.observe_window(initial).map_err(anyhow::Error::msg)?;
    ensure!(cleared.smashed && cleared.glass_removed && !cleared.open);
    println!("REPORTED WINDOW TRACE OK (stationary open/close, counter traversal by E/menu, fixed lock failure, async denial, smash and clear)");
    Ok(())
}

/// Restart the supported native state from an isolated copy of a Java fixture.
/// This command never selects the user's personal save.
pub fn run_native_save(root: &Path, fixture: &Path, output: &Path) -> Result<()> {
    use zomboid_engine::zombie::{
        characters::{iso_player::player_db, stats::CharacterStat},
        inventory::runtime::item::Kind,
        sandbox_options::SandboxOptions,
    };
    let source = output.join("source");
    let destination = output.join("restart");
    std::fs::create_dir(output)?;
    std::fs::create_dir(&source)?;
    for file in [
        "WorldDictionary.bin",
        "map_meta.bin",
        "map_basements.bin",
        "recorded_media.bin",
        "vehicles.db",
    ] {
        std::fs::copy(fixture.join(file), source.join(file))?;
    }
    std::fs::copy(
        fixture.join("fixture_players.db"),
        source.join("players.db"),
    )?;
    std::fs::write(source.join("opaque.bin"), b"preserve me")?;
    let before = std::fs::read(source.join("players.db"))?;
    let center = (8139.5, 11664.5);
    let mut scene = scene::load_streaming(root, Some(&source), center.0, center.1, 2, false)?;
    let mut worker =
        AsyncWorldStreamer::spawn(root.to_owned(), Some(source.clone()), center, 2, false)
            .map_err(anyhow::Error::msg)?;
    let p = (8136, 11670, 0);
    let other = (8136, 11669, 0);
    let mut actor = player(root, &scene, other, D::S)?;
    actor
        .configure_inventory(Some(&source), false)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .restore_saved_keys(&scene, &source, &source.join("players.db"), 1, None)
            .map_err(anyhow::Error::msg)?
            == 6
    );
    {
        let scripts = actor
            .inventory_ui
            .scripts(&scene)
            .map_err(anyhow::Error::msg)?;
        let inv = &mut actor.controller.player.inventory;
        let r = inv.root;
        inv.with_world(
            &scripts,
            &SandboxOptions::default(),
            &DesktopPlayer::inventory_clock(None),
            1.,
            |w| {
                let key = w
                    .items
                    .iter()
                    .position(|i| i.id == 1111)
                    .ok_or("missing key")?;
                let ring = w
                    .items
                    .iter()
                    .find(|i| i.id == 2222)
                    .ok_or("missing ring")?;
                let Kind::KeyRing {
                    container: Some(inner),
                    ..
                } = ring.kind
                else {
                    return Err("missing ring container".into());
                };
                w.remove_item(r, key)?;
                w.add_item(inner, key)?;
                Ok(())
            },
        )
        .map_err(anyhow::Error::msg)?;
        inv.with_equipment_world(
            &scripts,
            &SandboxOptions::default(),
            &DesktopPlayer::inventory_clock(None),
            1.,
            |w, e| {
                let nails = w
                    .items
                    .iter()
                    .position(|i| i.id == 4444)
                    .ok_or("missing nails")?;
                e.set_hand(
                    w,
                    r,
                    zomboid_engine::zombie::characters::player_equipment::HandSlot::Primary,
                    Some(nails),
                )?;
                Ok(())
            },
        )
        .map_err(anyhow::Error::msg)?;
    }
    actor
        .controller
        .player
        .stats
        .set(CharacterStat::Hunger, 0.42);
    let open = target(&mut actor, &scene, p, 2, DoorOutcome::Toggle)?;
    worker
        .toggle_door_target(open)
        .map_err(anyhow::Error::msg)?;
    ensure!(wait_door(&mut worker, &mut scene, open)?.map_err(anyhow::Error::msg)?);
    state(&scene, p, 2, true)?;
    worker
        .request(center.0 + 64., center.1)
        .map_err(anyhow::Error::msg)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    while scene.stream_chunk_resident(p.0.div_euclid(8), p.1.div_euclid(8)) {
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::Failed(e) => return Err(anyhow!(e)),
                _ => return Err(anyhow!("unexpected completion")),
            }
        }
        ensure!(Instant::now() < deadline, "parking timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    let request = actor
        .prepare_native_export(&scene, None, destination.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        worker
            .export_native_interactions(request)
            .map_err(anyhow::Error::msg)?
            > 0
    );
    ensure!(std::fs::read(source.join("players.db"))? == before);
    ensure!(std::fs::read(destination.join("opaque.bin"))? == b"preserve me");
    let request = actor
        .prepare_native_export(&scene, None, destination.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        worker.export_native_interactions(request).is_err(),
        "existing destination replaced"
    );
    let mut request = actor
        .prepare_native_export(&scene, None, output.join("bad-row"), true)
        .map_err(anyhow::Error::msg)?;
    request
        .player_update
        .as_mut()
        .unwrap()
        .expected
        .data
        .push(0);
    ensure!(
        worker.export_native_interactions(request).is_err(),
        "stale row admitted"
    );
    ensure!(!output.join("bad-row").exists());
    ensure!(!std::fs::read_dir(output)?.any(|p| p.is_ok_and(|p| p
        .file_name()
        .to_string_lossy()
        .starts_with(".deadoxide-stage-"))));
    std::fs::write(source.join("opaque.bin"), b"changed concurrently")?;
    let request = actor
        .prepare_native_export(&scene, None, output.join("stale-source"), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        worker.export_native_interactions(request).is_err(),
        "changed source admitted"
    );
    ensure!(!output.join("stale-source").exists());
    drop(worker);
    drop(actor);
    drop(scene);
    let row = player_db::load_local_players(&destination.join("players.db"))
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|p| p.sql_id == 1)
        .ok_or_else(|| anyhow!("missing restarted row"))?;
    ensure!((row.x, row.y, row.z) == (8136.5, 11669.5, 0.));
    let scene = scene::load_streaming(root, Some(&destination), center.0, center.1, 2, false)?;
    state(&scene, p, 2, true)?;
    ensure!(!scene.test_collide_adjacent(other, 0, 1, 0));
    let mut actor = player(root, &scene, other, D::S)?;
    actor
        .configure_inventory(Some(&destination), false)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .restore_saved_keys(
                &scene,
                &destination,
                &destination.join("players.db"),
                1,
                None
            )
            .map_err(anyhow::Error::msg)?
            == 6
    );
    ensure!(actor.controller.player.stats.get(CharacterStat::Hunger) == 0.42);
    let inv = &actor.controller.player.inventory;
    ensure!(
        inv.equipment()
            .primary()
            .is_some_and(|h| inv.items()[h].id == 4444),
        "native restart lost held item"
    );
    ensure!(inv.equipment().secondary().is_none());
    {
        let scripts = actor
            .inventory_ui
            .scripts(&scene)
            .map_err(anyhow::Error::msg)?;
        let inv = &mut actor.controller.player.inventory;
        inv.with_world(
            &scripts,
            &SandboxOptions::default(),
            &DesktopPlayer::inventory_clock(None),
            1.,
            |w| {
                let key = w
                    .items
                    .iter()
                    .find(|i| i.id == 1111)
                    .ok_or("missing restarted key")?;
                let ring = w
                    .items
                    .iter()
                    .find(|i| i.id == 2222)
                    .ok_or("missing restarted ring")?;
                let Kind::KeyRing {
                    container: Some(inner),
                    ..
                } = ring.kind
                else {
                    return Err("missing ring container".into());
                };
                if key.container != Some(inner) {
                    return Err("restart ownership mismatch".into());
                }
                Ok(())
            },
        )
        .map_err(anyhow::Error::msg)?;
    }
    std::fs::write(output.join("rewritten-player.bin"), row.data)?;
    println!("NATIVE SAVE TRACE OK (parked door, nested key, held item, stats, coordinates, opaque file, no overwrite, source unchanged, restart)");
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires original mixed Java fixture and installed game assets"]
fn real_native_save_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/oracle/pz-oracle-saved-player-fixture-mixed/Saves/Multiplayer/oracle");
    let temp = tempfile::tempdir()?;
    run_native_save(&root, &fixture, &temp.path().join("native-restart"))
}

/// Native original crate, actual original ISContextMenu and ISDigitalCode,
/// staged inventory and worker lock commit. No interactive game process.
pub fn run_code_lock(root: &Path, fixture: &Path, output: &Path) -> Result<()> {
    use crate::lua_inventory::{LuaInventory, WorldMenuSelection};
    use zomboid_engine::{
        java_nio::{ByteBuffer, ByteBufferWriter},
        zombie::{
            lua::ui_runtime::{DrawCommand, MouseEvent},
            sandbox_options::SandboxOptions,
        },
    };
    use zomboid_scene::scene::locks::LockAction as A;
    let p = (8283, 11667, 0);
    let approach = (8282, 11667, 0);
    let mut scene = scene::load_streaming(root, Some(fixture), 8283.5, 11667.5, 1, false)?;
    let mut actor = player(root, &scene, approach, D::E)?;
    actor
        .configure_inventory(Some(fixture), false)
        .map_err(anyhow::Error::msg)?;
    let item = {
        let scripts = actor
            .inventory_ui
            .scripts(&scene)
            .map_err(anyhow::Error::msg)?;
        let inv = &mut actor.controller.player.inventory;
        let r = inv.root;
        let raw = std::fs::read(fixture.join("fixture_CombinationPadlock.bin"))?;
        let mut framed = ByteBufferWriter::new();
        framed.put_int(raw.len() as i32);
        framed.put_bytes(&raw);
        let mut b = ByteBuffer::wrap(framed.bytes());
        inv.with_world(
            &scripts,
            &SandboxOptions::default(),
            &DesktopPlayer::inventory_clock(None),
            1.,
            |w| {
                let i = w
                    .load_item(&mut b, 249)?
                    .ok_or("original combination padlock not decoded")?;
                if b.remaining() != 0 {
                    return Err("unconsumed lock item".into());
                }
                w.add_item(r, i)?;
                Ok(i)
            },
        )
        .map_err(anyhow::Error::msg)?
    };
    let lock_target = |scene: &Scene| {
        scene
            .lock_targets(approach)
            .into_iter()
            .find(|t| t.square == p && t.object_index == 1)
            .ok_or_else(|| anyhow!("crate not reachable"))
    };
    let labels = |ui: &mut LuaInventory| -> Result<Vec<(String, [f32; 2])>> {
        Ok(ui
            .draw_commands((1280, 720))
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .filter_map(|c| match c {
                DrawCommand::Text { text, position, .. } => {
                    Some((String::from_utf16_lossy(&text), position))
                }
                _ => None,
            })
            .collect())
    };
    let click = |ui: &mut LuaInventory, pos: [f32; 2]| -> Result<Option<WorldMenuSelection>> {
        let x = f64::from(pos[0]) + 2.;
        let y = f64::from(pos[1]) + 2.;
        let mut selected = None;
        for event in [
            MouseEvent::Move { x, y },
            MouseEvent::Down { x, y, button: 0 },
            MouseEvent::Up { x, y, button: 0 },
        ] {
            if let Some(s) = ui.window_menu_mouse(event).map_err(anyhow::Error::msg)? {
                ensure!(selected.is_none());
                selected = Some(s);
            }
        }
        Ok(selected)
    };
    let find = |ui: &mut LuaInventory, name: &str| -> Result<[f32; 2]> {
        let all = labels(ui)?;
        all.iter()
            .find(|(label, _)| label.eq_ignore_ascii_case(name))
            .map(|(_, p)| *p)
            .ok_or_else(|| anyhow!("missing {name:?} in {all:?}"))
    };
    let open =
        |ui: &mut LuaInventory, actor: &DesktopPlayer, scene: &Scene, name: &str| -> Result<()> {
            ui.open_lock_menu(actor, lock_target(scene)?, 100., 100.)
                .map_err(anyhow::Error::msg)?;
            let pos = find(ui, name)?;
            ensure!(click(ui, pos)?.is_none());
            ensure!(ui.code_dialog_open());
            Ok(())
        };
    let choose = |ui: &mut LuaInventory, digits: [usize; 3]| -> Result<()> {
        let all = labels(ui)?;
        let mut arrows = all
            .iter()
            .filter(|(s, _)| s == "^")
            .map(|(_, p)| *p)
            .collect::<Vec<_>>();
        arrows.sort_by(|a, b| a[0].total_cmp(&b[0]));
        ensure!(
            arrows.len() == 3,
            "original increment buttons missing: {all:?}"
        );
        for (pos, n) in arrows.into_iter().zip(digits) {
            for _ in 0..n {
                ensure!(click(ui, pos)?.is_none());
            }
        }
        Ok(())
    };
    // Exercise the new contextual walk on the actual lock fixture.
    // Choose a reachable distant floor, not a synthetic teleport in the action.
    let mut ui = {
        let start = ((-3i32)..=3)
            .flat_map(|dx| ((-3i32)..=3).map(move |dy| (approach.0 + dx, approach.1 + dy, 0)))
            .filter(|s| s.0.abs_diff(approach.0) + s.1.abs_diff(approach.1) >= 3)
            .find(|&s| scene.context_path(s, approach).is_ok())
            .ok_or_else(|| anyhow!("no distant lock fixture approach"))?;
        // Spawn the diagnostic actor at this real resident start; actual
        // action below moves exclusively through the player controller.
        let mut distant = player(root, &scene, start, D::E)?;
        distant.controller.player.inventory = actor.controller.player.inventory.clone();
        distant
            .configure_inventory(Some(fixture), false)
            .map_err(anyhow::Error::msg)?;
        let mut distant_ui = LuaInventory::new(
            root,
            (1280, 720),
            distant
                .inventory_snapshot(&scene, None)
                .map_err(anyhow::Error::msg)?,
        )
        .map_err(anyhow::Error::msg)?;
        let target = lock_target(&scene)?;
        distant_ui
            .open_lock_menu(&distant, target, 100., 100.)
            .map_err(anyhow::Error::msg)?;
        let pos = find(&mut distant_ui, "Use Combination Padlock")?;
        ensure!(click(&mut distant_ui, pos)? == Some(WorldMenuSelection::Code(target, Some(item))));
        ensure!(!distant_ui.code_dialog_open());
        distant
            .request_context_code(&scene, target, Some(item))
            .map_err(anyhow::Error::msg)?;
        ensure!(distant
            .advance_context_door(&mut scene, None, None, Some(&mut distant_ui), true)
            .is_err());
        ensure!(distant.collision.square() == Some(start) && !distant.window_action_busy());
        distant
            .request_context_code(&scene, target, Some(item))
            .map_err(anyhow::Error::msg)?;
        for _ in 0..1800 {
            distant
                .advance_context_door(&mut scene, None, None, Some(&mut distant_ui), false)
                .map_err(anyhow::Error::msg)?;
            if distant_ui.code_dialog_open() {
                break;
            }
            distant
                .tick(&scene, [false; 4], false, false, None, |_, _| {})
                .map_err(anyhow::Error::msg)?;
        }
        ensure!(
            distant_ui.code_dialog_open()
                && distant.collision.square() == Some(approach)
                && !distant.window_action_busy()
        );
        let cancel = find(&mut distant_ui, "Cancel")?;
        ensure!(click(&mut distant_ui, cancel)?.is_none());
        ensure!(
            lock_target(&scene)?.code == 0
                && distant.controller.player.inventory.items()[item]
                    .container
                    .is_some()
        );
        // Continue the actual installation with this same actor, rather than
        // substituting a newly spawned adjacent player for the timed action.
        actor = distant;
        println!("DISTANT LOCK TRACE OK (Lua selection, cancellation, collision approach, delayed original code dialog)");
        distant_ui
    };
    // 000 is not a valid installation. The original dialog closes without
    // queuing an action. Cancel and sub-tile movement also leave state intact.
    open(&mut ui, &actor, &scene, "Use Combination Padlock")?;
    let ok = find(&mut ui, "OK")?;
    ensure!(click(&mut ui, ok)?.is_none());
    ensure!(!ui.code_dialog_open() && lock_target(&scene)?.code == 0);
    open(&mut ui, &actor, &scene, "Use Combination Padlock")?;
    let cancel = find(&mut ui, "Cancel")?;
    ensure!(click(&mut ui, cancel)?.is_none() && !ui.code_dialog_open());
    open(&mut ui, &actor, &scene, "Use Combination Padlock")?;
    let pos = actor.position();
    ui.update_code_position([pos.x + 0.01, pos.y, pos.z])
        .map_err(anyhow::Error::msg)?;
    ensure!(!ui.code_dialog_open() && lock_target(&scene)?.code == 0);
    open(&mut ui, &actor, &scene, "Use Combination Padlock")?;
    choose(&mut ui, [3, 2, 1])?;
    let ok = find(&mut ui, "OK")?;
    let target = lock_target(&scene)?;
    let selected = click(&mut ui, ok)?;
    ensure!(
        selected
            == Some(WorldMenuSelection::Lock(
                target,
                A::InstallCode { item, code: 321 }
            )),
        "unexpected dialog result {selected:?}"
    );
    let mut worker = AsyncWorldStreamer::spawn(
        root.to_owned(),
        Some(fixture.to_owned()),
        (8283.5, 11667.5),
        1,
        false,
    )
    .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .complete_lock_action(
                &mut scene,
                None,
                Some(&mut worker),
                target,
                A::InstallCode { item, code: 321 }
            )
            .is_err(),
        "untimed lock mutation accepted"
    );
    actor
        .request_lock_action(&scene, None, target, A::InstallCode { item, code: 321 })
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor.tick_lock_action(None, true).is_none() && !actor.window_action_busy(),
        "cancellation queued mutation"
    );
    actor
        .request_lock_action(&scene, None, target, A::InstallCode { item, code: 321 })
        .map_err(anyhow::Error::msg)?;
    let mut complete = None;
    for _ in 0..300 {
        if let Some(s) = actor.tick_lock_action(None, false) {
            complete = Some(s);
            break;
        }
    }
    let (target, action) = complete.ok_or_else(|| anyhow!("code action did not complete"))?;
    actor
        .complete_lock_action(&mut scene, None, Some(&mut worker), target, action)
        .map_err(anyhow::Error::msg)?;
    ensure!(lock_target(&scene)?.code == 321);
    ensure!(actor.controller.player.inventory.items()[item]
        .container
        .is_none());
    ensure!(
        actor
            .complete_lock_action(&mut scene, None, Some(&mut worker), target, action)
            .is_err(),
        "stale code installation accepted"
    );
    ui.sync_world(&mut actor, &scene, None, true)
        .map_err(anyhow::Error::msg)?;
    open(&mut ui, &actor, &scene, "Remove Combination Padlock")?;
    choose(&mut ui, [3, 2, 2])?;
    let ok = find(&mut ui, "OK")?;
    ensure!(click(&mut ui, ok)?.is_none() && lock_target(&scene)?.code == 321);
    open(&mut ui, &actor, &scene, "Remove Combination Padlock")?;
    // Exercise the scoped keyboard-entry adapter as well as the original
    // increment buttons used above.
    let mut zeros = labels(&mut ui)?
        .into_iter()
        .filter(|(s, _)| s == "0")
        .map(|(_, p)| p)
        .collect::<Vec<_>>();
    zeros.sort_by(|a, b| a[0].total_cmp(&b[0]));
    ensure!(zeros.len() == 3, "missing numeric fields: {zeros:?}");
    for (pos, digit) in zeros.into_iter().zip([3, 2, 1]) {
        ensure!(click(&mut ui, pos)?.is_none());
        ui.code_digit(digit).map_err(anyhow::Error::msg)?;
    }
    let ok = find(&mut ui, "OK")?;
    let target = lock_target(&scene)?;
    ensure!(click(&mut ui, ok)? == Some(WorldMenuSelection::Lock(target, A::RemoveCode(321))));
    // Export the authoritative worker's locked state, then reload independently.
    worker
        .export_native_interactions(scene::NativeInteractionExport {
            destination: output.to_owned(),
            player_inventory: None,
            player_update: None,
            containers: vec![],
        })
        .map_err(anyhow::Error::msg)?;
    let saved = scene::load_streaming(root, Some(output), 8283.5, 11667.5, 1, false)?;
    ensure!(lock_target(&saved)?.code == 321);
    drop(saved);
    actor
        .request_lock_action(&scene, None, target, A::RemoveCode(321))
        .map_err(anyhow::Error::msg)?;
    let mut complete = None;
    for _ in 0..300 {
        if let Some(s) = actor.tick_lock_action(None, false) {
            complete = Some(s);
            break;
        }
    }
    let (target, action) =
        complete.ok_or_else(|| anyhow!("remove code action did not complete"))?;
    actor
        .complete_lock_action(&mut scene, None, Some(&mut worker), target, action)
        .map_err(anyhow::Error::msg)?;
    ensure!(lock_target(&scene)?.code == 0);
    let inv = &actor.controller.player.inventory;
    ensure!(
        inv.containers()[inv.root]
            .items
            .iter()
            .filter(|&&i| inv.items()[i].full_type == "Base.CombinationPadlock")
            .count()
            == 1
    );
    let removed = output.with_extension("removed");
    worker
        .export_native_interactions(scene::NativeInteractionExport {
            destination: removed.clone(),
            player_inventory: None,
            player_update: None,
            containers: vec![],
        })
        .map_err(anyhow::Error::msg)?;
    drop(worker);
    drop(scene);
    let saved = scene::load_streaming(root, Some(&removed), 8283.5, 11667.5, 1, false)?;
    ensure!(lock_target(&saved)?.code == 0);
    println!("DIGITAL CODE TRACE OK (original menu and dialog, 000/wrong/cancel/movement denial, timed action, worker, two native reloads, returned item)");
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires original constructed lock fixture and installed Lua/assets"]
fn real_code_lock_dialog() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/constructed-lock-probe/pz-oracle-constructed-lock/Saves/Multiplayer/oracle");
    let temp = tempfile::tempdir()?;
    run_code_lock(&root, &fixture, &temp.path().join("locked"))
}

/// Actual original player fixture -> original context widget -> animated
/// welding -> staged worker mutation -> parked native snapshot -> restart.
pub fn run_welding(root: &Path, fixture: &Path, output: &Path) -> Result<()> {
    run_metal_work(root, fixture, output, false)
}
pub fn run_bars(root: &Path, fixture: &Path, output: &Path) -> Result<()> {
    run_metal_work(root, fixture, output, true)
}
fn run_metal_work(root: &Path, fixture: &Path, output: &Path, bars: bool) -> Result<()> {
    use crate::{
        desktop_player::WindowMenuAction as A,
        lua_inventory::{LuaInventory, WorldMenuSelection},
    };
    use zomboid_engine::zombie::{
        characters::iso_player::player_db,
        lua::ui_runtime::{DrawCommand, MouseEvent},
    };
    use zomboid_scene::scene::metal_barricade::MetalBarricadeMutation;
    let (
        torch_id,
        material_id,
        old_worn,
        new_worn,
        initial_count,
        remaining_count,
        spare_type,
        install_action,
        install_label,
    ) = if bars {
        (
            6100,
            6104,
            6111,
            6112,
            11,
            8,
            "Base.NoseStud_Silver",
            A::MetalBars,
            "Barricade (metal bars)",
        )
    } else {
        (
            5551,
            5552,
            5553,
            5554,
            5,
            4,
            "Base.Glasses",
            A::MetalSheet,
            "Barricade (metal sheet)",
        )
    };
    let viewport = if bars { (1280, 1440) } else { (1280, 720) };
    let source = output.join("source");
    let destination = output.join("installed");
    std::fs::create_dir(output)?;
    std::fs::create_dir(&source)?;
    for file in [
        "WorldDictionary.bin",
        "map_meta.bin",
        "map_basements.bin",
        "recorded_media.bin",
        "vehicles.db",
    ] {
        std::fs::copy(fixture.join(file), source.join(file))?;
    }
    if bars {
        std::fs::copy(fixture.join("map_zone.bin"), source.join("map_zone.bin"))?;
    }
    let zone_before = if bars {
        Some(std::fs::read(source.join("map_zone.bin"))?)
    } else {
        None
    };
    let zone_after = if bars {
        Some(std::fs::read(fixture.join("fixture_zone_marked.bin"))?)
    } else {
        None
    };
    std::fs::copy(
        fixture.join("fixture_players.db"),
        source.join("players.db"),
    )?;
    let original = std::fs::read(source.join("players.db"))?;
    let center = (8283.5, 11667.5);
    let radius = 4;
    let mut scene = scene::load_streaming(root, Some(&source), center.0, center.1, radius, false)?;
    let (_, dir, t) = scene
        .find_window_aux_fixture()
        .ok_or_else(|| anyhow!("no admitted authored work window"))?;
    let at = t.span.0;
    println!("WELDING fixture {t:?}");
    let mut actor = player(root, &scene, at, dir)?;
    actor
        .configure_inventory(Some(&source), false)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .restore_saved_keys(&scene, &source, &source.join("players.db"), 1, None)
            .map_err(anyhow::Error::msg)?
            == initial_count,
        "original welding inventory not admitted"
    );
    let check = |p: &DesktopPlayer, uses: i32, secondary: Option<i32>, worn: i32| -> Result<()> {
        let inv = &p.controller.player.inventory;
        let e = inv.equipment();
        ensure!(
            e.primary()
                .is_some_and(|h| inv.items()[h].id == torch_id && inv.items()[h].uses == uses),
            "torch identity/fuel"
        );
        ensure!(
            e.secondary().map(|h| inv.items()[h].id) == secondary,
            "secondary identity"
        );
        ensure!(e.worn().len() == if bars { 2 } else { 1 }, "worn count");
        ensure!(
            e.worn().iter().any(|r| inv.items()[r.item].id == worn),
            "worn identity"
        );
        let xp = &p.controller.player.xp;
        ensure!(
            xp.xp_map.get("MetalWelding").copied().unwrap_or(0.0)
                == if bars {
                    if uses == 10 {
                        70.0
                    } else {
                        76.0
                    }
                } else if uses == 10 {
                    0.0
                } else {
                    6.0
                },
            "incorrect welding XP"
        );
        ensure!(
            p.controller.player.perk_level("MetalWelding") == if bars && uses < 10 { 1 } else { 0 },
            "incorrect welding level"
        );
        if bars {
            ensure!(
                e.worn().iter().any(|r| inv.items()[r.item].id == 6110),
                "glasses lost while wearing nose accessory"
            );
            ensure!(
                xp.xp_map_multiplier.contains_key("MetalWelding") == (uses == 10),
                "incorrect welding book multiplier lifetime"
            );
            use zomboid_engine::zombie::inventory::runtime::item::Kind;
            let ring = inv
                .items()
                .iter()
                .find(|i| i.id == 6120)
                .ok_or_else(|| anyhow!("missing original ring"))?;
            let Kind::KeyRing {
                container: Some(c), ..
            } = ring.kind
            else {
                return Err(anyhow!("wrong native ring class"));
            };
            ensure!(
                ring.container == Some(inv.root) && inv.containers()[c].items.len() == 1,
                "ring ownership"
            );
            let nested = &inv.items()[inv.containers()[c].items[0]];
            ensure!(
                nested.id == 6121
                    && nested.container == Some(c)
                    && matches!(nested.kind, Kind::Key { key_id: 7612, .. }),
                "nested original key changed"
            );
        }
        Ok(())
    };
    check(&actor, 10, Some(material_id), old_worn)?;
    if bars {
        let loader =
            crate::character_renderer::equipment_visual::EquipmentAssetLoader::new(root, false)
                .map_err(anyhow::Error::msg)?;
        let inv = &actor.controller.player.inventory;
        for i in inv.items().iter().filter(|i| i.clothing().is_some()) {
            let c = i
                .clothing()
                .ok_or_else(|| anyhow!("missing native accessory"))?;
            loader
                .load_worn(&c.asset, &c.visual, actor.skinning())
                .map_err(anyhow::Error::msg)?;
        }
        let held = inv
            .equipment()
            .secondary()
            .ok_or_else(|| anyhow!("missing MetalBar hand"))?;
        let scripts = &scene
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing scene state"))?
            .world
            .scripts;
        loader
            .load_live_held(
                scripts,
                &inv.items()[held],
                crate::character_renderer::equipment_visual::Hand::Secondary,
            )
            .map_err(anyhow::Error::msg)?;
    }
    let snapshot = actor
        .inventory_snapshot(&scene, None)
        .map_err(anyhow::Error::msg)?;
    let spare = snapshot
        .items
        .iter()
        .find(|i| i.full_type == spare_type)
        .ok_or_else(|| anyhow!("missing spare glasses"))?
        .name
        .clone();
    let mut ui = LuaInventory::new(root, viewport, snapshot).map_err(anyhow::Error::msg)?;
    let labels = |ui: &mut LuaInventory| -> Result<Vec<(String, [f32; 2])>> {
        Ok(ui
            .draw_commands(viewport)
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .filter_map(|c| match c {
                DrawCommand::Text { text, position, .. } => {
                    Some((String::from_utf16_lossy(&text), position))
                }
                _ => None,
            })
            .collect())
    };
    let find = |ui: &mut LuaInventory, name: &str| -> Result<[f32; 2]> {
        let all = labels(ui)?;
        all.iter()
            .find(|(label, _)| label.eq_ignore_ascii_case(name))
            .map(|(_, p)| *p)
            .ok_or_else(|| anyhow!("missing {name:?}: {all:?}"))
    };
    // Use the real inventory context and original timed Wear action.
    actor.inventory_ui.open = true;
    ui.set_inventory_visible(true).map_err(anyhow::Error::msg)?;
    let all = labels(&mut ui)?;
    let row = all
        .iter()
        .find(|(s, p)| s == &spare && p[0] < 640.)
        .ok_or_else(|| anyhow!("missing spare row {all:?}"))?
        .1;
    let x = f64::from(row[0]) + 2.;
    let y = f64::from(row[1]) + 2.;
    for event in [
        MouseEvent::Move { x, y },
        MouseEvent::Down { x, y, button: 1 },
        MouseEvent::Up { x, y, button: 1 },
    ] {
        ui.mouse(event, &mut actor, &scene, None)
            .map_err(anyhow::Error::msg)?;
    }
    let pos = find(&mut ui, "Wear")?;
    let x = f64::from(pos[0]) + 2.;
    let y = f64::from(pos[1]) + 2.;
    for event in [
        MouseEvent::Move { x, y },
        MouseEvent::Down { x, y, button: 0 },
        MouseEvent::Up { x, y, button: 0 },
    ] {
        ui.mouse(event, &mut actor, &scene, None)
            .map_err(anyhow::Error::msg)?;
    }
    ensure!(ui.timed_action_active(), "original Wear not queued");
    for _ in 0..500 {
        if !ui.timed_action_active() {
            break;
        }
        actor
            .controller
            .set_inventory_action(ui.equipment_animation());
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        ui.tick(&mut actor, &scene, None, false)
            .map_err(anyhow::Error::msg)?;
    }
    actor.controller.set_inventory_action(None);
    ensure!(!ui.timed_action_active());
    check(&actor, 10, Some(material_id), new_worn)?;
    // The UI completes after the player's tick. Allow the next idle update
    // to clear the previous inventory action and its animation state.
    for _ in 0..30 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
    }
    println!("WELDING restored hands and replaced worn accessory");
    if bars {
        // Actual original inventory menu selection, not only restored hands.
        let snapshot = actor
            .inventory_snapshot(&scene, None)
            .map_err(anyhow::Error::msg)?;
        for (id, equip_option) in [
            (torch_id, "Equip Primary"),
            (material_id, "Equip Secondary"),
        ] {
            let item_name = snapshot
                .items
                .iter()
                .find(|i| i.id == id)
                .ok_or_else(|| anyhow!("missing metal equipment row"))?
                .name
                .clone();
            for option in ["Unequip", equip_option] {
                let rows = labels(&mut ui)?;
                let row = if let Some((_, row)) = rows
                    .iter()
                    .find(|(label, pos)| label == &item_name && pos[0] < 640.)
                {
                    *row
                } else {
                    // The original groups unequipped weapons by name, not condition.
                    // Expand the stack and select the exact original inventory-order child.
                    let (_, header) = rows
                        .iter()
                        .find(|(label, pos)| {
                            label.starts_with(&format!("{item_name} (")) && pos[0] < 640.
                        })
                        .ok_or_else(|| anyhow!("missing metal equipment row {rows:?}"))?;
                    let (x, y) = (f64::from(header[0]) - 20., f64::from(header[1]) + 2.);
                    for event in [
                        MouseEvent::Move { x, y },
                        MouseEvent::Down { x, y, button: 0 },
                        MouseEvent::Up { x, y, button: 0 },
                    ] {
                        ui.mouse(event, &mut actor, &scene, None)
                            .map_err(anyhow::Error::msg)?;
                    }
                    let inv = &actor.controller.player.inventory;
                    let index = inv.containers()[inv.root]
                        .items
                        .iter()
                        .filter(|&&h| inv.items()[h].full_type == "Base.MetalBar")
                        .position(|&h| inv.items()[h].id == id)
                        .ok_or_else(|| anyhow!("missing bar child"))?;
                    let expanded = labels(&mut ui)?;
                    let details: Vec<_> = expanded
                        .iter()
                        .filter(|(label, pos)| {
                            label == "Condition:" && pos[0] < 640. && pos[1] > header[1]
                        })
                        .collect();
                    let (_, detail) = details.get(index).ok_or_else(|| {
                        anyhow!("missing expanded bar child {index}: {expanded:?}")
                    })?;
                    [detail[0], detail[1]]
                };
                let (x, y) = (f64::from(row[0]) + 2., f64::from(row[1]) + 2.);
                for event in [
                    MouseEvent::Move { x, y },
                    MouseEvent::Down { x, y, button: 1 },
                    MouseEvent::Up { x, y, button: 1 },
                ] {
                    ui.mouse(event, &mut actor, &scene, None)
                        .map_err(anyhow::Error::msg)?;
                }
                let pos = find(&mut ui, option)?;
                let (x, y) = (f64::from(pos[0]) + 2., f64::from(pos[1]) + 2.);
                for event in [
                    MouseEvent::Move { x, y },
                    MouseEvent::Down { x, y, button: 0 },
                    MouseEvent::Up { x, y, button: 0 },
                ] {
                    ui.mouse(event, &mut actor, &scene, None)
                        .map_err(anyhow::Error::msg)?;
                }
                ensure!(
                    ui.timed_action_active(),
                    "torch equipment action did not start"
                );
                for _ in 0..500 {
                    if !ui.timed_action_active() {
                        break;
                    }
                    actor
                        .controller
                        .set_inventory_action(ui.equipment_animation());
                    actor
                        .tick(&scene, [false; 4], false, false, None, |_, _| {})
                        .map_err(anyhow::Error::msg)?;
                    ui.tick(&mut actor, &scene, None, false)
                        .map_err(anyhow::Error::msg)?;
                }
                actor.controller.set_inventory_action(None);
                ensure!(!ui.timed_action_active());
                for _ in 0..30 {
                    actor
                        .tick(&scene, [false; 4], false, false, None, |_, _| {})
                        .map_err(anyhow::Error::msg)?;
                }
                let enabled = actor
                    .window_menu_options(&scene, t)
                    .iter()
                    .any(|(a, _, enabled)| *a == install_action && *enabled);
                ensure!(enabled, "owned materials should admit contextual equipment");
                ensure!(
                    actor.metal_preflight(&scene, t, false, true).is_ok()
                        == (option == equip_option),
                    "direct welding must still require exact hands"
                );
                if option == "Unequip" {
                    let before = actor.controller.player.inventory.containers()
                        [actor.controller.player.inventory.root]
                        .items
                        .clone();
                    ensure!(actor
                        .request_window_menu_action(&scene, t, install_action)
                        .map_err(anyhow::Error::msg)?
                        .is_none());
                    ensure!(
                        actor.window_action_busy(),
                        "contextual equipment job missing"
                    );
                    ensure!(
                        actor
                            .advance_door_metal(&mut scene, None, None, &mut ui, true)
                            .is_err(),
                        "contextual cancellation accepted"
                    );
                    ensure!(
                        !actor.window_action_busy()
                            && actor.controller.player.inventory.containers()
                                [actor.controller.player.inventory.root]
                                .items
                                == before
                    );
                    ensure!(scene.observe_window(t).map_err(anyhow::Error::msg)? == t);
                }
            }
            check(&actor, 10, Some(material_id), new_worn)?;
        }
        println!("BARS actual inventory unequip/equip torch and bar, direct preflight and contextual cancellation verified");
    }
    actor.inventory_ui.open = false;
    ui.set_inventory_visible(false)
        .map_err(anyhow::Error::msg)?;
    let select = |ui: &mut LuaInventory,
                  p: &DesktopPlayer,
                  scene: &Scene,
                  target: WindowTarget,
                  action: A,
                  label: &str|
     -> Result<()> {
        ui.open_window_menu(p, scene, target, 100., 100.)
            .map_err(anyhow::Error::msg)?;
        let pos = find(ui, label)?;
        let x = f64::from(pos[0]) + 2.;
        let y = f64::from(pos[1]) + 2.;
        let mut selection = None;
        for event in [
            MouseEvent::Move { x, y },
            MouseEvent::Down { x, y, button: 0 },
            MouseEvent::Up { x, y, button: 0 },
        ] {
            if let Some(s) = ui.window_menu_mouse(event).map_err(anyhow::Error::msg)? {
                selection = Some(s);
            }
        }
        ensure!(
            selection == Some(WorldMenuSelection::Window(target, action)),
            "wrong metal selection {selection:?}"
        );
        Ok(())
    };
    select(&mut ui, &actor, &scene, t, install_action, install_label)?;
    ensure!(actor
        .request_window_menu_action(&scene, t, install_action)
        .map_err(|e| anyhow!("first welding request: {e}"))?
        .is_none());
    actor
        .tick(
            &scene,
            [true, false, false, false],
            false,
            false,
            None,
            |_, _| {},
        )
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !actor.window_action_busy()
            && actor
                .take_window_mutation()
                .map_err(anyhow::Error::msg)?
                .is_none(),
        "movement failed to cancel metal action"
    );
    check(&actor, 10, Some(material_id), new_worn)?;
    ensure!(scene.observe_window(t).map_err(anyhow::Error::msg)? == t);
    // Movement cancels the queued action and legitimately changes the
    // player's movement state. Release the key before asking again.
    for _ in 0..30 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
    }
    ensure!(actor
        .request_window_menu_action(&scene, t, install_action)
        .map_err(|e| anyhow!("second welding request: {e}"))?
        .is_none());
    let mut started = false;
    for _ in 0..120 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        if actor
            .controller
            .active_window_aux_animations()
            .iter()
            .any(|n| n == "Bob_IdleBlowtorch_High")
        {
            started = true;
            break;
        }
    }
    ensure!(started, "welding clip did not start before interruption");
    actor
        .tick(
            &scene,
            [true, false, false, false],
            false,
            false,
            None,
            |_, _| {},
        )
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !actor.window_action_busy()
            && actor
                .take_window_mutation()
                .map_err(anyhow::Error::msg)?
                .is_none(),
        "active welding failed to cancel"
    );
    check(&actor, 10, Some(material_id), new_worn)?;
    ensure!(scene.observe_window(t).map_err(anyhow::Error::msg)? == t);
    for _ in 0..30 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
    }
    println!("WELDING pending and active cancellation preserved equipment and world");
    ensure!(actor
        .request_window_menu_action(&scene, t, install_action)
        .map_err(|e| anyhow!("third welding request: {e}"))?
        .is_none());
    let mut worker =
        AsyncWorldStreamer::spawn(root.to_owned(), Some(source.clone()), center, radius, false)
            .map_err(anyhow::Error::msg)?;
    let mut saw_clip = false;
    let mut completed = false;
    for _ in 0..600 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        saw_clip |= actor
            .controller
            .active_window_aux_animations()
            .iter()
            .any(|n| n == "Bob_IdleBlowtorch_High");
        if let Some((target, m)) = actor.take_window_mutation().map_err(anyhow::Error::msg)? {
            ensure!(target == t && m == M::MetalWorkReady);
            actor
                .complete_metal_work(&mut scene, None, Some(&mut worker), target)
                .map_err(anyhow::Error::msg)?;
            completed = true;
            break;
        }
    }
    ensure!(
        saw_clip && completed,
        "original welding animation did not complete"
    );
    check(&actor, 9, None, new_worn)?;
    let inv = &actor.controller.player.inventory;
    if bars {
        for id in 6101..=6103 {
            ensure!(
                inv.items()
                    .iter()
                    .find(|i| i.id == id)
                    .is_some_and(|i| i.container.is_none()),
                "wrong bar consumption order"
            );
        }
        ensure!(
            inv.items()
                .iter()
                .find(|i| i.id == 6104)
                .is_some_and(|i| i.container == Some(inv.root) && i.condition == 4),
            "equipped fourth bar lost"
        );
    } else {
        ensure!(inv
            .items()
            .iter()
            .find(|i| i.id == material_id)
            .is_some_and(|i| i.container.is_none()));
    }
    ensure!(
        actor.window_action_busy(),
        "metal publication must protect closure and inventory"
    );
    ensure!(
        scene.observe_window(t).map_err(anyhow::Error::msg)? == t,
        "optimistic scene mutation"
    );
    let deadline = Instant::now() + Duration::from_secs(120);
    while actor.window_action_busy() {
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::WindowResult {
                    target,
                    mutation,
                    result,
                } => {
                    ensure!(target == t && mutation == M::MetalWorkReady);
                    actor
                        .complete_window_mutation(&scene, None, target, mutation, result)
                        .map_err(anyhow::Error::msg)?;
                }
                Completion::Failed(e) => return Err(anyhow!(e)),
                _ => return Err(anyhow!("unexpected metal completion")),
            }
        }
        ensure!(Instant::now() < deadline, "metal publication timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    let after = scene.observe_window(t).map_err(anyhow::Error::msg)?;
    ensure!(after.barricade.is_some_and(|b| if bars {
        b.metal_health == 0 && b.metal_bar_health == 2500
    } else {
        b.metal_health == 2500 && b.metal_bar_health == 0
    }));
    ensure!(
        worker
            .apply_metal_mutation(MetalBarricadeMutation {
                target: t,
                health: 2500,
                bars
            })
            .is_err(),
        "stale installation accepted"
    );
    println!("WELDING worker acknowledged exact FIFO publication");
    worker
        .request(center.0 + 96., center.1)
        .map_err(anyhow::Error::msg)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    while scene.stream_chunk_resident(at.0.div_euclid(8), at.1.div_euclid(8)) {
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::Failed(e) => return Err(anyhow!(e)),
                _ => return Err(anyhow!("unexpected park completion")),
            }
        }
        ensure!(Instant::now() < deadline, "metal chunk parking timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    let request = actor
        .prepare_native_export(&scene, None, destination.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        worker
            .export_native_interactions(request)
            .map_err(anyhow::Error::msg)?
            > 0
    );
    ensure!(std::fs::read(source.join("players.db"))? == original);
    if let (Some(before), Some(expected)) = (&zone_before, &zone_after) {
        ensure!(
            std::fs::read(source.join("map_zone.bin"))? == *before,
            "source zone mutated"
        );
        ensure!(
            std::fs::read(destination.join("map_zone.bin"))? == *expected,
            "zone flag differs from original Java save"
        );
        println!("BARS construction zone matched original full native map_zone.bin");
    }
    drop(worker);
    drop(actor);
    drop(ui);
    drop(scene);
    let row = player_db::load_local_players(&destination.join("players.db"))
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|p| p.sql_id == 1)
        .ok_or_else(|| anyhow!("missing rewritten player"))?;
    std::fs::write(output.join("rewritten-player.bin"), &row.data)?;
    let mut scene = scene::load_streaming(
        root,
        Some(&destination),
        at.0 as f32 + 0.5,
        at.1 as f32 + 0.5,
        2,
        false,
    )?;
    let t = scene
        .window_in_direction(at, dir)
        .map_err(anyhow::Error::msg)?
        .ok_or_else(|| anyhow!("native saved metal window missing"))?;
    ensure!(t.barricade.is_some_and(|b| if bars {
        b.metal_bar_health == 2500
    } else {
        b.metal_health == 2500
    }));
    let mut actor = player(root, &scene, at, dir)?;
    actor
        .configure_inventory(Some(&destination), false)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .restore_saved_keys(
                &scene,
                &destination,
                &destination.join("players.db"),
                1,
                None
            )
            .map_err(anyhow::Error::msg)?
            == remaining_count
    );
    check(&actor, 9, None, new_worn)?;
    let snapshot = actor
        .inventory_snapshot(&scene, None)
        .map_err(anyhow::Error::msg)?;
    let mut ui = LuaInventory::new(root, viewport, snapshot).map_err(anyhow::Error::msg)?;
    select(
        &mut ui,
        &actor,
        &scene,
        t,
        A::RemoveMetal,
        "Remove metal barricade",
    )?;
    actor
        .request_window_menu_action(&scene, t, A::RemoveMetal)
        .map_err(anyhow::Error::msg)?;
    let mut complete = false;
    let mut saw_clip = false;
    for _ in 0..600 {
        actor
            .tick(&scene, [false; 4], false, false, None, |_, _| {})
            .map_err(anyhow::Error::msg)?;
        saw_clip |= actor
            .controller
            .active_window_aux_animations()
            .iter()
            .any(|n| n == "Bob_IdleBlowtorch_High");
        if let Some((target, m)) = actor.take_window_mutation().map_err(anyhow::Error::msg)? {
            ensure!(target == t && m == M::MetalWorkReady);
            actor
                .complete_metal_work(&mut scene, None, None, target)
                .map_err(anyhow::Error::msg)?;
            complete = true;
            break;
        }
    }
    ensure!(complete && saw_clip, "remove did not complete");
    check(&actor, 8, None, new_worn)?;
    ensure!(scene
        .observe_window(t)
        .map_err(anyhow::Error::msg)?
        .barricade
        .is_none());
    let inv = &actor.controller.player.inventory;
    if bars {
        ensure!(
            inv.containers()[inv.root]
                .items
                .iter()
                .filter(|&&i| inv.items()[i].full_type == "Base.MetalBar"
                    && inv.items()[i].condition == 1)
                .count()
                == 3
        );
    } else {
        ensure!(inv.containers()[inv.root]
            .items
            .iter()
            .any(
                |&i| inv.items()[i].full_type == "Base.SheetMetal" && inv.items()[i].condition == 5
            ));
    }
    let final_dir = output.join("removed");
    let req = actor
        .prepare_native_export(&scene, None, final_dir.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        scene
            .export_native_interactions(req)
            .map_err(anyhow::Error::msg)?
            > 0
    );
    if let Some(expected) = &zone_after {
        ensure!(
            std::fs::read(final_dir.join("map_zone.bin"))? == *expected,
            "construction flag lost after removal and second export"
        );
    }
    drop(actor);
    drop(ui);
    drop(scene);
    let scene = scene::load_streaming(
        root,
        Some(&final_dir),
        at.0 as f32 + 0.5,
        at.1 as f32 + 0.5,
        2,
        false,
    )?;
    let t = scene
        .window_in_direction(at, dir)
        .map_err(anyhow::Error::msg)?
        .ok_or_else(|| anyhow!("removed saved window missing"))?;
    ensure!(t.barricade.is_none());
    let mut actor = player(root, &scene, at, dir)?;
    actor
        .configure_inventory(Some(&final_dir), false)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        actor
            .restore_saved_keys(&scene, &final_dir, &final_dir.join("players.db"), 1, None)
            .map_err(anyhow::Error::msg)?
            == initial_count
    );
    check(&actor, 8, None, new_worn)?;
    let row = player_db::load_local_players(&final_dir.join("players.db"))
        .map_err(anyhow::Error::msg)?
        .into_iter()
        .find(|p| p.sql_id == 1)
        .ok_or_else(|| anyhow!("missing removed player"))?;
    std::fs::write(output.join("removed-player.bin"), &row.data)?;
    println!("WELDING TRACE OK (original worn replacement, context, animation, cancellation, stale rejection, staged worker, parked save, restart, sync removal, second restart)");
    Ok(())
}
#[cfg(test)]
#[test]
#[ignore = "requires original welding player fixture and installed assets"]
fn real_welding_equipment_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture=std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/welding-player-probe/pz-oracle-welding-player/Saves/Multiplayer/oracle");
    if let Some(output) = std::env::var_os("DEADOXIDE_WELDING_TRACE_OUTPUT") {
        return run_welding(&root, &fixture, &std::path::PathBuf::from(output));
    }
    let temp = tempfile::tempdir()?;
    run_welding(&root, &fixture, &temp.path().join("welding"))
}

#[cfg(test)]
#[test]
#[ignore = "requires original bars player fixture and installed assets"]
fn real_metal_bars_equipment_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../target/oracle/bars-player-probe/pz-oracle-bars-player/Saves/Multiplayer/oracle",
    );
    if let Some(output) = std::env::var_os("DEADOXIDE_BARS_TRACE_OUTPUT") {
        return run_bars(&root, &fixture, &std::path::PathBuf::from(output));
    }
    let temp = tempfile::tempdir()?;
    run_bars(&root, &fixture, &temp.path().join("bars"))
}

/// Private original Java door fixture, real contextual Lua equipment/actions,
/// authoritative worker, parked export and two native restarts.
pub fn run_door_metal(root: &Path, fixture: &Path, output: &Path) -> Result<()> {
    use crate::{
        desktop_player::WindowMenuAction as A,
        lua_inventory::{LuaInventory, WorldMenuSelection},
    };
    use zomboid_engine::zombie::characters::iso_player::player_db;
    use zomboid_engine::zombie::{
        inventory::runtime::item::Kind,
        lua::ui_runtime::{DrawCommand, MouseEvent},
    };
    use zomboid_scene::scene::metal_barricade::{DoorMetalTarget, MetalBarricadeMutation};
    const ORD: (i32, i32, i32) = (8283, 11667, 0);
    const BUILT: (i32, i32, i32) = (8285, 11669, 0);
    const START: (i32, i32, i32) = (8281, 11665, 0);
    let nested_materials = fixture.join("fixture_nested.txt").exists();
    let viewport = (1280, 720);
    let source = output.join("source");
    std::fs::create_dir(output)?;
    std::fs::create_dir_all(source.join("map/1035"))?;
    for file in [
        "WorldDictionary.bin",
        "map_meta.bin",
        "map_basements.bin",
        "map_zone.bin",
        "recorded_media.bin",
        "vehicles.db",
        "map/1035/1458.bin",
    ] {
        std::fs::copy(fixture.join(file), source.join(file))?;
    }
    std::fs::copy(
        fixture.join("fixture_players.db"),
        source.join("players.db"),
    )?;
    let original_db = std::fs::read(source.join("players.db"))?;
    let original_chunk = std::fs::read(source.join("map/1035/1458.bin"))?;
    let original_zone = std::fs::read(source.join("map_zone.bin"))?;
    let expected_zone = std::fs::read(fixture.join("fixture_zone_marked.bin"))?;
    let select = |ui: &mut LuaInventory,
                  p: &DesktopPlayer,
                  s: &Scene,
                  t: DoorMetalTarget,
                  a: A,
                  label: &str|
     -> Result<()> {
        ui.open_context_metal_door_menu(p, s, t, 240., 160.)
            .map_err(anyhow::Error::msg)?;
        let mut pos = None;
        for c in ui.draw_commands(viewport).map_err(anyhow::Error::msg)? {
            if let DrawCommand::Text { text, position, .. } = c {
                if String::from_utf16_lossy(&text) == label {
                    pos = Some(position);
                }
            }
        }
        let [x, y] = pos.ok_or_else(|| anyhow!("missing door metal Lua option {label}"))?;
        let (x, y) = (f64::from(x) + 2., f64::from(y) + 2.);
        let mut selection = None;
        for event in [
            MouseEvent::Move { x, y },
            MouseEvent::Down { x, y, button: 0 },
            MouseEvent::Up { x, y, button: 0 },
        ] {
            selection = ui
                .window_menu_mouse(event)
                .map_err(anyhow::Error::msg)?
                .or(selection);
        }
        ensure!(
            selection == Some(WorldMenuSelection::DoorMetal(t, a)),
            "door metal menu selection: {selection:?}"
        );
        Ok(())
    };
    let inspect = |p: &DesktopPlayer, fuel: i32, xp: f32, phase: i32| -> Result<()> {
        let inv = &p.controller.player.inventory;
        let root = &inv.containers()[inv.root].items;
        let torch = inv
            .items()
            .iter()
            .enumerate()
            .find(|(_, i)| i.id == 7100 && i.container.is_some())
            .map(|(h, _)| h)
            .ok_or_else(|| anyhow!("missing original torch"))?;
        ensure!(inv.items()[torch].uses == fuel);
        if phase > 0 {
            ensure!(inv.equipment().primary() == Some(torch));
        }
        ensure!(p.controller.player.xp.xp_map.get("MetalWelding") == Some(&xp));
        ensure!(p.controller.player.perk_level("MetalWelding") == if xp >= 75. { 1 } else { 0 });
        ensure!(
            p.controller
                .player
                .xp
                .xp_map_multiplier
                .contains_key("MetalWelding")
                == (xp < 75.)
        );
        ensure!(
            inv.equipment().worn().len() == 2
                && [7110, 7111].iter().all(|&id| inv
                    .equipment()
                    .worn()
                    .iter()
                    .any(|r| inv.items()[r.item].id == id))
        );
        let ring = root
            .iter()
            .copied()
            .find(|&h| inv.items()[h].id == 7120)
            .ok_or_else(|| anyhow!("missing ring"))?;
        let Kind::KeyRing {
            container: Some(c), ..
        } = inv.items()[ring].kind
        else {
            anyhow::bail!("wrong ring type");
        };
        ensure!(inv.containers()[c].items.len() == 1);
        let nested = &inv.items()[inv.containers()[c].items[0]];
        ensure!(
            nested.id == 7121
                && nested.container == Some(c)
                && matches!(nested.kind, Kind::Key { key_id: 7612, .. })
        );
        for id in [7101, 7102, 7103, 7104, 7105] {
            let expected = match id {
                7101 => phase < 2,
                7102..=7104 => phase < 3,
                _ => true,
            };
            ensure!(
                inv.items()
                    .iter()
                    .any(|i| i.container.is_some() && i.id == id)
                    == expected,
                "unexpected material {id} at phase {phase}"
            );
        }
        if nested_materials {
            let outer = inv
                .items()
                .iter()
                .find(|i| i.id == 7130 && i.container == Some(inv.root))
                .ok_or_else(|| anyhow!("outer bag lost"))?;
            let Kind::Bag {
                container: Some(c), ..
            } = outer.kind
            else {
                anyhow::bail!("outer bag codec");
            };
            let inner = inv
                .items()
                .iter()
                .find(|i| i.id == 7131 && i.container == Some(c))
                .ok_or_else(|| anyhow!("inner bag lost"))?;
            let Kind::Bag {
                container: Some(d), ..
            } = inner.kind
            else {
                anyhow::bail!("inner bag codec");
            };
            ensure!(inv.containers()[c].id == 8130 && inv.containers()[d].id == 8131);
            ensure!(
                inv.items()
                    .iter()
                    .any(|i| i.id == 7105 && i.container == Some(d)),
                "untouched bar moved"
            );
            if phase == 0 {
                ensure!(inv.items()[torch].container == Some(c));
            }
            if phase >= 3 {
                ensure!(
                    inv.containers()[c].items.len() == 1 && inv.containers()[d].items.len() == 1
                );
            }
        }
        if phase >= 3 {
            ensure!(inv.equipment().secondary().is_none());
        }
        if phase == 4 {
            ensure!(
                root.iter()
                    .filter(|&&h| inv.items()[h].full_type == "Base.MetalBar"
                        && inv.items()[h].condition == 1)
                    .count()
                    == 3
            );
            ensure!(
                root.iter()
                    .filter(|&&h| inv.items()[h].full_type == "Base.SheetMetal"
                        && inv.items()[h].condition == 5)
                    .count()
                    == 1
            );
        }
        Ok(())
    };
    let load_actor =
        |s: &Scene, dir: &Path, at: (i32, i32, i32), expected: usize| -> Result<DesktopPlayer> {
            let mut p = player(root, s, at, D::N)?;
            p.configure_inventory(Some(dir), false)
                .map_err(anyhow::Error::msg)?;
            ensure!(
                p.restore_saved_keys(s, dir, &dir.join("players.db"), 1, None)
                    .map_err(anyhow::Error::msg)?
                    == expected + if nested_materials { 2 } else { 0 }
            );
            Ok(p)
        };
    fn poll(
        worker: &mut AsyncWorldStreamer,
        scene: &mut Scene,
        actor: &mut DesktopPlayer,
    ) -> Result<()> {
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                }
                Completion::DoorResult { target, result } => {
                    actor.complete_door_mutation(target);
                    actor
                        .acknowledge_metal_close(scene, target, &result)
                        .map_err(anyhow::Error::msg)?;
                    ensure!(result.map_err(anyhow::Error::msg)?, "close failed");
                }
                Completion::DoorMetalResult { mutation } => actor
                    .acknowledge_door_metal(scene, mutation)
                    .map_err(anyhow::Error::msg)?,
                Completion::Failed(e) => anyhow::bail!("{e}"),
                _ => anyhow::bail!("unexpected completion in door metal trace"),
            }
        }
        Ok(())
    }
    fn drive(
        actor: &mut DesktopPlayer,
        scene: &mut Scene,
        ui: &mut LuaInventory,
        mut worker: Option<&mut AsyncWorldStreamer>,
        cancel_animation: bool,
    ) -> Result<()> {
        let mut saw_equip = false;
        let mut saw_work = false;
        let mut saw_walk = false;
        let mut committed = false;
        let start = actor.collision.square();
        let deadline = Instant::now() + Duration::from_secs(150);
        for tick in 0..3600 {
            if let Some(w) = worker.as_deref_mut() {
                poll(w, scene, actor)?;
            }
            if !actor.window_action_busy() && !ui.timed_action_active() {
                break;
            }
            let cancel = cancel_animation && saw_work;
            let advanced = actor.advance_door_metal(scene, None, worker.as_deref_mut(), ui, cancel);
            if cancel {
                ensure!(advanced.is_err(), "active door action was not cancelled");
                ensure!(
                    !actor.window_action_busy(),
                    "cancelled action remained busy"
                );
                ensure!(!committed);
                println!("DOOR METAL cancellation after actual welding clip");
                return Ok(());
            }
            advanced.map_err(anyhow::Error::msg)?;
            saw_equip |= ui.timed_action_active();
            actor
                .controller
                .set_inventory_action(ui.equipment_animation());
            actor
                .tick(scene, [false; 4], false, false, None, |_, _| {})
                .map_err(anyhow::Error::msg)?;
            saw_walk |= actor.collision.square() != start;
            saw_work |= actor
                .controller
                .active_window_aux_animations()
                .iter()
                .any(|n| n == "Bob_IdleBlowtorch_High");
            if actor
                .complete_door_metal_event(scene, None, worker.as_deref_mut())
                .map_err(anyhow::Error::msg)?
            {
                ensure!(!committed, "duplicate construction event");
                committed = true;
            }
            if ui.timed_action_active() {
                ui.tick(actor, scene, None, false)
                    .map_err(anyhow::Error::msg)?;
            }
            if tick % 20 == 0 {
                ensure!(Instant::now() < deadline, "door action timed out");
            }
            if committed && worker.is_some() {
                std::thread::sleep(Duration::from_millis(2));
            } else if worker.is_some() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        ensure!(
            !cancel_animation && saw_work && committed && !actor.window_action_busy(),
            "door action incomplete"
        );
        println!("DOOR METAL complete walk={saw_walk} equip={saw_equip} animation={saw_work}");
        Ok(())
    }
    let mut scene = scene::load_streaming(root, Some(&source), 8283.5, 11667.5, 3, false)?;
    ensure!(
        !scene.context_path_edge((8284, 11669, 0), BUILT),
        "closed door edge traversable"
    );
    let detour = scene
        .context_path((8284, 11669, 0), BUILT)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        detour.len() > 1 && detour.last() == Some(&BUILT),
        "no true route around closed door"
    );
    ensure!(scene.context_path(START, (9999, 9999, 0)).is_err());
    ensure!(
        scene
            .door_metal_target((8285, 11665, 0), 1, (8285, 11665, 0), &[])
            .is_err(),
        "canBarricade=false admitted"
    );
    let mut actor = load_actor(&scene, &source, START, 10)?;
    inspect(&actor, 10, 70., 0)?;
    ensure!(actor
        .controller
        .player
        .inventory
        .equipment()
        .primary()
        .is_none());
    let mut ui = LuaInventory::new(
        root,
        viewport,
        actor
            .inventory_snapshot(&scene, None)
            .map_err(anyhow::Error::msg)?,
    )
    .map_err(anyhow::Error::msg)?;
    let mut worker = AsyncWorldStreamer::spawn(
        root.to_owned(),
        Some(source.clone()),
        (8283.5, 11667.5),
        3,
        false,
    )
    .map_err(anyhow::Error::msg)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let mut ready = false;
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    scene.accept_stream_snapshot(s)?;
                    ready = true;
                }
                Completion::Failed(e) => anyhow::bail!("{e}"),
                _ => anyhow::bail!("unexpected initial completion"),
            }
        }
        if ready {
            break;
        }
        ensure!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    if nested_materials {
        // Select exact original door through its contextual menu from a
        // distant resident square, cancel, then walk and close by worker.
        let start = actor.collision.square().unwrap();
        let candidates = scene.context_door_approaches(ORD, 1, &[]);
        let t = candidates
            .into_iter()
            .filter(|t| t.open && t.outcome == DoorOutcome::Toggle)
            .filter_map(|t| {
                scene
                    .context_path(start, t.approach())
                    .ok()
                    .map(|path| (path.len(), t))
            })
            .min_by_key(|(n, _)| *n)
            .ok_or_else(|| anyhow!("no distant open-door approach"))?
            .1;
        ui.open_door_menu(&actor, &scene, t, 240., 160.)
            .map_err(anyhow::Error::msg)?;
        let mut pos = None;
        for cmd in ui.draw_commands(viewport).map_err(anyhow::Error::msg)? {
            if let DrawCommand::Text { text, position, .. } = cmd {
                if String::from_utf16_lossy(&text) == "Close Door" {
                    pos = Some(position);
                }
            }
        }
        let [x, y] = pos.ok_or_else(|| anyhow!("missing original close menu"))?;
        let (x, y) = (f64::from(x) + 2., f64::from(y) + 2.);
        let mut selection = None;
        for event in [
            MouseEvent::Move { x, y },
            MouseEvent::Down { x, y, button: 0 },
            MouseEvent::Up { x, y, button: 0 },
        ] {
            selection = ui
                .window_menu_mouse(event)
                .map_err(anyhow::Error::msg)?
                .or(selection);
        }
        ensure!(selection == Some(WorldMenuSelection::Door(t)));
        actor
            .request_context_door(&scene, t)
            .map_err(anyhow::Error::msg)?;
        ensure!(actor
            .advance_context_door(&mut scene, None, Some(&mut worker), Some(&mut ui), true)
            .is_err());
        ensure!(actor.collision.square() == Some(start) && !actor.window_action_busy());
        actor
            .request_context_door(&scene, t)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..1800 {
            poll(&mut worker, &mut scene, &mut actor)?;
            if !actor.window_action_busy() {
                break;
            }
            actor
                .advance_context_door(&mut scene, None, Some(&mut worker), Some(&mut ui), false)
                .map_err(anyhow::Error::msg)?;
            actor
                .tick(&scene, [false; 4], false, false, None, |_, _| {})
                .map_err(anyhow::Error::msg)?;
            std::thread::sleep(Duration::from_millis(1));
        }
        ensure!(
            !actor.window_action_busy()
                && actor.collision.square() == Some(t.approach())
                && start != t.approach()
        );
        ensure!(
            !scene
                .observe_door_metal(
                    scene
                        .door_metal_target(ORD, 1, ORD, &[])
                        .map_err(anyhow::Error::msg)?
                )
                .map_err(anyhow::Error::msg)?
                .door
                .open
        );
        let closed = scene
            .context_door_approaches(ORD, 1, &[])
            .into_iter()
            .filter(|t| !t.open && t.outcome == DoorOutcome::Toggle)
            .filter_map(|t| {
                scene
                    .context_path(actor.collision.square().unwrap(), t.approach())
                    .ok()
                    .map(|p| (p.len(), t))
            })
            .min_by_key(|(n, _)| *n)
            .ok_or_else(|| anyhow!("no reopen approach"))?
            .1;
        actor
            .request_context_door(&scene, closed)
            .map_err(anyhow::Error::msg)?;
        for _ in 0..1800 {
            poll(&mut worker, &mut scene, &mut actor)?;
            if !actor.window_action_busy() {
                break;
            }
            actor
                .advance_context_door(&mut scene, None, Some(&mut worker), Some(&mut ui), false)
                .map_err(anyhow::Error::msg)?;
            actor
                .tick(&scene, [false; 4], false, false, None, |_, _| {})
                .map_err(anyhow::Error::msg)?;
            std::thread::sleep(Duration::from_millis(1));
        }
        ensure!(!actor.window_action_busy());
        println!("DISTANT DOOR TRACE OK (Lua selection, cancellation, real root motion, worker close/reopen)");
    }
    let t = scene
        .door_metal_target(ORD, 1, ORD, &[])
        .map_err(anyhow::Error::msg)?;
    ensure!(t.door.open, "original open door fixture");
    select(
        &mut ui,
        &actor,
        &scene,
        t,
        A::MetalSheet,
        "Barricade (metal sheet)",
    )?;
    let before_cancel = actor.collision.square();
    actor
        .request_door_metal(&scene, t, A::MetalSheet)
        .map_err(anyhow::Error::msg)?;
    ensure!(actor
        .advance_door_metal(&mut scene, None, Some(&mut worker), &mut ui, true)
        .is_err());
    ensure!(actor.collision.square() == before_cancel && !actor.window_action_busy());
    inspect(&actor, 10, 70., 0)?;
    actor
        .request_door_metal(&scene, t, A::MetalSheet)
        .map_err(anyhow::Error::msg)?;
    drive(&mut actor, &mut scene, &mut ui, Some(&mut worker), true)?;
    let closed = scene.observe_door_metal(t).map_err(anyhow::Error::msg)?;
    ensure!(
        !closed.door.open && closed.barricade.is_none(),
        "cancelled open door start did not close exactly"
    );
    ensure!(actor.collision.square() == Some(ORD));
    inspect(&actor, 10, 70., 1)?;
    actor
        .request_door_metal(&scene, closed, A::MetalSheet)
        .map_err(anyhow::Error::msg)?;
    drive(&mut actor, &mut scene, &mut ui, Some(&mut worker), false)?;
    inspect(&actor, 9, 76., 2)?;
    let installed = scene
        .observe_door_metal(closed)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        installed.barricade.is_some_and(|b| b.metal_health == 2500)
            && installed.door.outcome == DoorOutcome::Barricaded
    );
    ensure!(
        worker
            .apply_door_metal_mutation(MetalBarricadeMutation {
                target: closed,
                health: 2500,
                bars: false
            })
            .is_err(),
        "stale sheet admitted"
    );
    let t = scene
        .door_metal_target(BUILT, 1, BUILT, &[])
        .map_err(anyhow::Error::msg)?;
    select(
        &mut ui,
        &actor,
        &scene,
        t,
        A::MetalBars,
        "Barricade (metal bars)",
    )?;
    actor
        .request_door_metal(&scene, t, A::MetalBars)
        .map_err(anyhow::Error::msg)?;
    drive(&mut actor, &mut scene, &mut ui, Some(&mut worker), false)?;
    inspect(&actor, 8, 82., 3)?;
    let bars = scene.observe_door_metal(t).map_err(anyhow::Error::msg)?;
    ensure!(
        bars.barricade.is_some_and(|b| b.metal_bar_health == 2500)
            && bars.door.outcome == DoorOutcome::Barricaded
    );
    ensure!(
        worker
            .apply_door_metal_mutation(MetalBarricadeMutation {
                target: t,
                health: 2500,
                bars: true
            })
            .is_err(),
        "stale bars admitted"
    );
    worker
        .request(8379.5, 11667.5)
        .map_err(anyhow::Error::msg)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    while scene.stream_chunk_resident(1035, 1458) {
        poll(&mut worker, &mut scene, &mut actor)?;
        ensure!(Instant::now() < deadline, "park door chunk timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    let installed_dir = output.join("installed");
    let request = actor
        .prepare_native_export(&scene, None, installed_dir.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        worker
            .export_native_interactions(request)
            .map_err(anyhow::Error::msg)?
            > 0
    );
    ensure!(
        std::fs::read(source.join("players.db"))? == original_db
            && std::fs::read(source.join("map/1035/1458.bin"))? == original_chunk
            && std::fs::read(source.join("map_zone.bin"))? == original_zone
    );
    ensure!(
        std::fs::read(installed_dir.join("map_zone.bin"))? == expected_zone,
        "construction zone differs from Java"
    );
    drop(worker);
    drop(ui);
    drop(actor);
    drop(scene);
    let dump = |dir: &Path, path: &Path| -> Result<()> {
        let row = player_db::load_local_players(&dir.join("players.db"))
            .map_err(anyhow::Error::msg)?
            .into_iter()
            .find(|p| p.sql_id == 1)
            .ok_or_else(|| anyhow!("missing native player"))?;
        std::fs::write(path, row.data)?;
        Ok(())
    };
    dump(&installed_dir, &output.join("installed-player.bin"))?;
    let mut scene = scene::load_streaming(root, Some(&installed_dir), 8283.5, 11667.5, 2, false)?;
    let mut actor = load_actor(&scene, &installed_dir, BUILT, 6)?;
    inspect(&actor, 8, 82., 3)?;
    let mut ui = LuaInventory::new(
        root,
        viewport,
        actor
            .inventory_snapshot(&scene, None)
            .map_err(anyhow::Error::msg)?,
    )
    .map_err(anyhow::Error::msg)?;
    for (square, bars) in [(BUILT, true), (ORD, false)] {
        let t = scene
            .door_metal_target(square, 1, square, &[])
            .map_err(anyhow::Error::msg)?;
        ensure!(
            t.barricade.is_some_and(|b| if bars {
                b.metal_bar_health == 2500
            } else {
                b.metal_health == 2500
            }),
            "native restart lost barricade"
        );
        select(
            &mut ui,
            &actor,
            &scene,
            t,
            A::RemoveMetal,
            "Remove metal barricade",
        )?;
        actor
            .request_door_metal(&scene, t, A::RemoveMetal)
            .map_err(anyhow::Error::msg)?;
        drive(&mut actor, &mut scene, &mut ui, None, false)?;
        ensure!(scene
            .observe_door_metal(t)
            .map_err(anyhow::Error::msg)?
            .barricade
            .is_none());
    }
    inspect(&actor, 6, 82., 4)?;
    let removed_dir = output.join("removed");
    let request = actor
        .prepare_native_export(&scene, None, removed_dir.clone(), true)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        scene
            .export_native_interactions(request)
            .map_err(anyhow::Error::msg)?
            > 0
    );
    ensure!(std::fs::read(removed_dir.join("map_zone.bin"))? == expected_zone);
    drop(ui);
    drop(actor);
    drop(scene);
    let scene = scene::load_streaming(root, Some(&removed_dir), 8283.5, 11667.5, 2, false)?;
    let actor = load_actor(&scene, &removed_dir, ORD, 10)?;
    inspect(&actor, 6, 82., 4)?;
    for square in [ORD, BUILT] {
        let t = scene
            .door_metal_target(square, 1, square, &[])
            .map_err(anyhow::Error::msg)?;
        ensure!(
            !t.door.open && t.barricade.is_none(),
            "second restart changed door"
        );
    }
    dump(&removed_dir, &output.join("removed-player.bin"))?;
    if nested_materials {
        println!("NESTED METAL TRACE OK (two native bag levels, timed transfer, preserved identities and untouched contents)");
    }
    println!("DOOR METAL TRACE OK (original native fixture, closed-edge detour, Lua auto-equip, open-door close, cancellation, FIFO, parked export, two restarts)");
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "requires DoorMetalFixtureProbe and original assets"]
fn real_door_metal_context_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/oracle/door-metal-probe/pz-oracle-door-metal/Saves/Multiplayer/oracle");
    if let Some(output) = std::env::var_os("DEADOXIDE_DOOR_METAL_TRACE_OUTPUT") {
        return run_door_metal(&root, &fixture, &std::path::PathBuf::from(output));
    }
    let temp = tempfile::tempdir()?;
    run_door_metal(&root, &fixture, &temp.path().join("door-metal"))
}

#[cfg(test)]
#[test]
#[ignore = "requires original nested-material native fixture"]
fn real_nested_metal_context_restart() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("PZ_ROOT")?);
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../target/oracle/nested-metal-probe/pz-oracle-nested-metal/Saves/Multiplayer/oracle",
    );
    if let Some(output) = std::env::var_os("DEADOXIDE_NESTED_METAL_OUTPUT") {
        return run_door_metal(&root, &fixture, &std::path::PathBuf::from(output));
    }
    let temp = tempfile::tempdir()?;
    run_door_metal(&root, &fixture, &temp.path().join("nested-metal"))
}
