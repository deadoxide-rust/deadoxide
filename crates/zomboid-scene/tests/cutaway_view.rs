//! The scene's per-frame wall cutaway against the oracle-proven answer of the engine's `cutaway` case: for the player in
//! the street north-west of the save's house (frame `nw_behind` of tests/cutaway_walk.txt: 8032.5 11551.5 z0, facing
//! south) the squares the original flags for player 0 are the ones below, as `pz-dump cutaway` prints them (`S` lines,
//! the cutaway flag a square answers for the frame), byte-identical to the original game's FBORenderCutaways
//! (`sh tools/oracle.sh cutaway`). The expected list is copied from that output, not computed here.
//!
//! Needs the game install and the save `2026-11-28_18-31-51` in `profile/Saves/Sandbox`; skipped without it.

use std::path::{Path, PathBuf};

use zomboid_engine::zombie::iso::lighting_lights::{player_torches, Lamp, LightItem};
use zomboid_scene::cutaway_view::{CutawayPlayer, CutawayView};
use zomboid_scene::scene;

/// (x, y, z, flag) of the `S` lines of frame `nw_behind`
const NW_BEHIND: [(i32, i32, i32, i32); 48] = [
    (8034, 11554, 0, 3),
    (8035, 11554, 0, 1),
    (8036, 11554, 0, 3),
    (8037, 11554, 0, 1),
    (8038, 11554, 0, 1),
    (8039, 11554, 0, 1),
    (8034, 11555, 0, 2),
    (8036, 11555, 0, 2),
    (8034, 11556, 0, 2),
    (8036, 11556, 0, 2),
    (8034, 11557, 0, 3),
    (8035, 11557, 0, 1),
    (8036, 11557, 0, 1),
    (8037, 11557, 0, 1),
    (8038, 11557, 0, 1),
    (8039, 11557, 0, 1),
    (8034, 11558, 0, 2),
    (8034, 11559, 0, 3),
    (8035, 11559, 0, 1),
    (8036, 11559, 0, 1),
    (8037, 11559, 0, 2),
    (8040, 11554, 0, 1),
    (8041, 11554, 0, 2),
    (8041, 11555, 0, 2),
    (8041, 11556, 0, 2),
    (8040, 11557, 0, 1),
    (8041, 11557, 0, 2),
    (8041, 11558, 0, 2),
    (8041, 11559, 0, 2),
    (8034, 11560, 0, 2),
    (8037, 11560, 0, 2),
    (8034, 11561, 0, 2),
    (8037, 11561, 0, 2),
    (8034, 11562, 0, 2),
    (8037, 11562, 0, 2),
    (8034, 11563, 0, 2),
    (8037, 11563, 0, 2),
    (8034, 11564, 0, 1),
    (8035, 11564, 0, 1),
    (8036, 11564, 0, 1),
    (8037, 11564, 0, 1),
    (8038, 11564, 0, 1),
    (8039, 11564, 0, 1),
    (8041, 11560, 0, 2),
    (8041, 11561, 0, 2),
    (8041, 11562, 0, 2),
    (8041, 11563, 0, 2),
    (8040, 11564, 0, 1),
];

fn paths() -> (PathBuf, PathBuf) {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    (
        manifest.join("../../.."),
        manifest.join("../../profile/Saves/Sandbox/2026-11-28_18-31-51"),
    )
}

#[test]
fn nw_behind_flags_equal_the_oracle() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let mut view = CutawayView::new();
    // the expected list is the headless `cutaway` oracle's, which sees nothing (no lighting thread)
    view.set_nothing_visible(true);
    let player = CutawayPlayer {
        x: 8032.5,
        y: 11551.5,
        z: 0.0,
        forward: (0.0, 1.0),
    };
    let changed = view.update(&scene, player, 1_000_000);
    let got: Vec<(i32, i32, i32, i32)> = view
        .frame()
        .flagged
        .iter()
        .map(|(&(x, y, z), &f)| (x, y, z, f))
        .collect();
    let mut want = NW_BEHIND.to_vec();
    want.sort_unstable();
    assert_eq!(got, want);
    // the walls of the cut squares were chosen
    assert!(!view.frame().objects.is_empty());
    assert!(!changed.is_empty());
    // the same frame again: nothing changes
    assert!(view.update(&scene, player, 1_000_100).is_empty());
}

/// The player inside the south-west room (the save's player, 8036.52 11561.73): with the placeholder visibility (the own room is
/// seen) the room's south wall (the north wall of the squares at y 11564) and east wall (the west wall of the squares at x 8037)
/// are cut. (screenshots/cutaway_game_load.png is a new game, not this save: docs/COMPATIBILITY.md, slice 3.) Not an oracle comparison:
/// the oracle probe has no visibility, so only these facts are asserted.
#[test]
fn inside_the_sw_room_its_south_and_east_walls_are_cut() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let mut view = CutawayView::new();
    let player = CutawayPlayer {
        x: 8036.52,
        y: 11561.73,
        z: 0.0,
        forward: (0.0, -1.0),
    };
    assert!(!view.update(&scene, player, 1_000_000).is_empty());
    let flagged = &view.frame().flagged;
    for x in 8034..=8039 {
        assert_eq!(
            flagged.get(&(x, 11564, 0)).map(|f| f & 1),
            Some(1),
            "south wall at x {x}"
        );
    }
    for y in 11559..=11563 {
        assert_eq!(
            flagged.get(&(8037, y, 0)).map(|f| f & 2),
            Some(2),
            "east wall at y {y}"
        );
    }
    assert!(
        !flagged.contains_key(&(8034, 11555, 0)),
        "the north-west room is not the player's"
    );
    // FBORenderCell.calculateObjectTargetAlpha: the doors in the cut walls are at 0.4, or at 0 when the player
    // could not see either side of them (IsoGridSquare.calculateWallAlphaCommon); the windows are between 0.1 and 0.75;
    // nothing outside of the cut squares and the 16 squares it tests in front of the player changes
    let state = scene.state.as_ref().expect("state");
    let mut doors = Vec::new();
    for (&(x, y, z, i), &alpha) in &view.frame().alphas {
        use zomboid_engine::zombie::iso::iso_object::ObjectKind;
        let square = state
            .chunks
            .iter()
            .flat_map(|c| c.get_squares_for_level(z).iter().flatten())
            .find(|q| (q.x, q.y) == (x, y))
            .expect("square");
        match &square.objects[i as usize].kind {
            ObjectKind::IsoDoor(d) => {
                assert!(flagged[&(x, y, z)] & if d.north { 1 } else { 2 } != 0);
                doors.push((x, y, alpha));
            }
            // a curtain takes the alpha of its window
            ObjectKind::IsoWindow(_) | ObjectKind::IsoCurtain(_) => {
                assert!((0.1..=0.75).contains(&alpha))
            }
            _ => assert!(
                [0.0, 0.05, 0.25, 0.4, 0.5, 0.66].contains(&alpha),
                "{alpha}"
            ),
        }
    }
    // the door of the room's own east wall, and one of the next room, behind that wall
    assert_eq!(doors, [(8037, 11560, 0.4), (8037, 11564, 0.0)]);
}

/// What is drawn over the player (FBORenderCell.shouldRenderBuildingSquare). From the street far from the save's house
/// every square over the ground floor is drawn (the roofs are on); with the player in the south-west room, the squares
/// over that house are left out. Not an oracle comparison: the rule's port is proven by the `cutaway` case.
#[test]
fn roofs_are_drawn_from_the_street_and_left_out_inside_the_house() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let over_house = |x: f32, y: f32| {
        let mut view = CutawayView::new();
        let player = CutawayPlayer {
            x,
            y,
            z: 0.0,
            forward: (0.0, -1.0),
        };
        view.update(&scene, player, 1_000_000);
        view.frame()
            .hidden
            .iter()
            .filter(|s| (8034..=8040).contains(&s.0) && (11554..=11563).contains(&s.1))
            .count()
    };
    assert_eq!(over_house(8020.5, 11575.5), 0, "from the street");
    assert!(over_house(8036.52, 11561.73) > 0, "inside the house");
}

/// A window made from the chunks of the previous one (the walk crosses three chunks) equals one
/// made from nothing at every step.
#[test]
fn a_window_reached_by_walking_equals_one_made_from_nothing() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    // reuse is off for revision 0: without this the test would compare two fresh windows
    assert_ne!(scene.fbo_chunk_revision(8036 / 8, 11561 / 8), 0);
    let at = |x: f32| CutawayPlayer {
        x,
        y: 11561.73,
        z: 0.0,
        forward: (0.0, -1.0),
    };
    let mut walked = CutawayView::new();
    let mut control = CutawayView::new();
    for (i, x) in [
        // (the steps inside one chunk keep the window: what it caches per square has to be of the right square)
        8012.52, 8020.52, 8028.52, 8036.52, 8036.52, 8034.52, 8038.52, 8036.52,
    ]
    .into_iter()
    .enumerate()
    {
        for view in [&mut walked, &mut control] {
            view.set_sky_light(Some(0x80_80_80));
            view.update(&scene, at(x), 1_000_000 + i as i64 * 10_000);
        }
        assert_eq!(walked.frame(), control.frame(), "x {x}");
        let light = control.light_map().expect("light");
        assert!(!light.is_empty());
        assert!(walked.light_map() == Some(light), "light at x {x}");
        // drops the window and what was kept of its chunks, not the squares seen
        control.set_lighting_thread(None).expect("no thread");
    }
    assert!(!walked.frame().flagged.is_empty());
}

/// A car that brings new chunks faster than a frame takes them to the lighting thread still has the light around it: the
/// light goes on with the chunks it has.
#[test]
fn the_light_follows_a_fast_car() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let mut view = CutawayView::with_radius(9);
    view.set_lighting_thread(Some(15)).expect("thread");
    view.set_sky_light(Some(0x80_80_80));
    let (mut lit, frames) = (0, 120);
    for i in 0..frames {
        // a chunk every six frames
        let x = 7980.5 + i as f32 * 8.0 / 6.0;
        let player = CutawayPlayer {
            x,
            y: 11570.5,
            z: 0.0,
            forward: (1.0, 0.0),
        };
        view.update(&scene, player, 1_000_000 + i * 16);
        let map = view.light_map().expect("light");
        lit += i32::from(map.contains_key(&(x as i32, 11570, 0)));
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    assert!(
        lit > 110,
        "the car's square has light in {lit} of {frames} frames"
    );
}

/// A flashlight and a siren lamp in the dark street south of the house light the squares around them, and only while they
/// are on; the lighting is then what it was. Not an oracle comparison (that is `lightingtorch`).
#[test]
fn moving_lights_light_the_street_until_they_go_out() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 45, 31, 45).expect("scene");
    let mut view = CutawayView::new();
    view.set_sky_light(Some(0));
    let player = CutawayPlayer {
        x: 8037.5,
        y: 11567.5,
        z: 0.0,
        forward: (0.0, -1.0),
    };
    let mut light = |lamps: Vec<Lamp>, items: &[LightItem]| {
        let torches = player_torches(items, 0, [player.x, player.y, 0.0], [0.0, -1.0]);
        view.set_moving_lights(lamps, &torches);
        view.update(&scene, player, 1_000_000);
        let map = view.light_map().expect("light");
        [(8037, 11565, 0), (8036, 11567, 0)].map(|at| map[&at].light_info)
    };
    let dark = light(Vec::new(), &[]);
    assert_eq!(dark, [[0.0; 3]; 2]);
    let torch = LightItem {
        distance: 15,
        strength: 1.0,
        cone: true,
        dot: 0.8,
    };
    let [ahead, beside] = light(Vec::new(), &[torch]);
    assert!(
        ahead[0] > ahead[1] && ahead[1] > ahead[2] && ahead[2] > 0.0,
        "{ahead:?}"
    );
    assert_eq!(beside, [0.0; 3]);
    let siren = Lamp {
        x: 8036,
        y: 11567,
        z: 0,
        rgb: [0.0, 0.0, 1.0],
        radius: 8,
        active: true,
    };
    let [_, beside] = light(vec![siren], &[]);
    assert!(beside[2] > 0.0 && beside[0] == 0.0, "{beside:?}");
    assert_eq!(light(Vec::new(), &[]), dark);
}

/// The game's window is the original's chunk map (19x19 chunks at 1920x1080 and up): it cuts the walls around the
/// player and sees the squares as a 9x9 one does, but for a few at the edge of the view, and goes on seeing past it. The rows
/// are walked from the window's edges to its middle, so its width changes which line of sight the cache holds there.
#[test]
fn a_wider_window_sees_the_same_squares() {
    let (root, save) = paths();
    if !save.join("map_ver.bin").is_file() || !root.join("media").is_dir() {
        eprintln!("skipped: no game install or save");
        return;
    }
    let scene = scene::load_region_from_save(&root, Some(&save), 31, 44, 31, 45).expect("scene");
    let player = CutawayPlayer {
        x: 8032.5,
        y: 11551.5,
        z: 0.0,
        forward: (0.0, -1.0),
    };
    let mut views = [CutawayView::new(), CutawayView::with_radius(9)];
    for view in &mut views {
        view.set_sky_light(Some(0xFFFFFF));
        view.update(&scene, player, 1_000_000);
    }
    let [near, wide] = &views;
    assert_eq!(near.frame().flagged, wide.frame().flagged);
    let (mut seen, mut other) = (0, 0);
    for y in 11551 - 24..=11551 + 24 {
        for x in 8032 - 24..=8032 + 24 {
            seen += usize::from(near.is_seen(x, y, 0));
            other += usize::from(near.is_seen(x, y, 0) != wide.is_seen(x, y, 0));
        }
    }
    assert!(other * 50 < seen, "{other} of {seen}");
    // the original's Lighting64.dll sees these two with 9x9 chunks and not with 19x19 (`lightingvis` run with both widths)
    for x in [8040, 8041] {
        assert!(near.is_seen(x, 11549, 0) && !wide.is_seen(x, 11549, 0));
    }
    let far = |v: &CutawayView| {
        (11551 - 70..11551 - 40)
            .flat_map(|y| (8032 - 70..8032 + 70).map(move |x| (x, y)))
            .filter(|&(x, y)| v.is_seen(x, y, 0))
            .count()
    };
    assert_eq!(far(near), 0);
    assert!(far(wide) > 0);
}
