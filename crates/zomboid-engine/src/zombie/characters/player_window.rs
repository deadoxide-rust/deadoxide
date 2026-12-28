//! Original window action decisions, independent of the animation and scene adapters.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAttempt {
    Struggle,
    Success,
    Fail,
    BreakLock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMutation {
    Toggle {
        open: bool,
    },
    BreakLock,
    Smash {
        floor_glass: Option<u8>,
    },
    RemoveGlass,
    ToggleCurtain,
    AddSheet,
    RemoveSheet,
    Barricade {
        plank_health: i32,
    },
    Unbarricade,
    /// Animation completion only; the desktop must prepare actual materials
    /// and commit a checked MetalBarricadeMutation, not a generic window edit.
    MetalWorkReady,
}

/// The original local window timed actions, excluding metalworking and remote actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAuxAction {
    RemoveGlass,
    AddSheet,
    RemoveSheet,
    Barricade { plank_health: i32 },
    Unbarricade { crowbar: bool, high: bool },
    MetalWork { remove: bool, welding: i32 },
}

impl WindowAuxAction {
    /// ISRemoveBrokenGlass/ISAddSheetAction/ISRemoveSheetAction/ISBarricadeAction/ISUnbarricadeAction.getDuration.
    pub fn duration(self, woodwork: i32, handy: bool) -> f32 {
        let handy = if handy { 20 } else { 0 };
        match self {
            Self::RemoveGlass => 100.0,
            Self::AddSheet | Self::RemoveSheet => 50.0,
            Self::Barricade { .. } => (100 - woodwork * 5 - handy) as f32,
            Self::Unbarricade { .. } | Self::MetalWork { remove: true, .. } => {
                (200 - woodwork * 5 - handy) as f32
            }
            Self::MetalWork {
                remove: false,
                welding,
            } => (170 - welding * 5 - handy) as f32,
        }
    }
    pub fn animation(self) -> &'static str {
        match self {
            Self::RemoveGlass | Self::AddSheet => "Loot",
            Self::RemoveSheet => "RemoveCurtain",
            Self::Barricade { .. } => "Build",
            Self::Unbarricade { .. } => "RemoveBarricade",
            Self::MetalWork { .. } => "BlowTorch",
        }
    }
    pub fn mutation(self) -> WindowMutation {
        match self {
            Self::RemoveGlass => WindowMutation::RemoveGlass,
            Self::AddSheet => WindowMutation::AddSheet,
            Self::RemoveSheet => WindowMutation::RemoveSheet,
            Self::Barricade { plank_health } => WindowMutation::Barricade { plank_health },
            Self::Unbarricade { .. } => WindowMutation::Unbarricade,
            Self::MetalWork { .. } => WindowMutation::MetalWorkReady,
        }
    }
    pub fn metabolic_target(self) -> f32 {
        match self {
            Self::AddSheet => 1.6,    // Metabolics.LightDomestic
            Self::RemoveSheet => 2.0, // HeavyDomestic
            _ => 3.2,                 // LightWork
        }
    }
}

/// zombie.ai.states.ClimbThroughWindowState.getClimbThroughWindowPositioningParams:
/// only a destroyed window with glass remaining draws the scratch decision.
pub fn climb_window_scratches(glass_remaining: bool, mut next: impl FnMut(i32) -> i32) -> bool {
    glass_remaining && next(2) == 0
}

/// zombie.ai.states.OpenWindowState.animEvent: choose the outcome at the end of the start clip.
pub fn open_window_start(locked: bool, permanent: bool, exterior: bool) -> WindowAttempt {
    if permanent || locked && exterior {
        WindowAttempt::Struggle
    } else {
        WindowAttempt::Success
    }
}

/// zombie.ai.states.OpenWindowState.onAttemptFinished: the ordered short-circuit draws.
/// Exertion, sound emitter draws and the scene mutation are applied by the state adapter.
pub fn open_window_attempt(
    strength: i32,
    burglar: bool,
    locked: bool,
    permanent: bool,
    exterior: bool,
    mut next: impl FnMut(i32) -> i32,
) -> WindowAttempt {
    if permanent {
        return WindowAttempt::Fail;
    }
    if !locked || !exterior {
        return WindowAttempt::Success;
    }
    let break_chance = if burglar { 5 } else { 10 };
    if next(100) < break_chance {
        return WindowAttempt::BreakLock;
    }
    // IsoGameCharacter.getBaseForceOpenChance
    let chance = match strength {
        2 | 3 => 4,
        4 | 5 => 6,
        6 | 7 => 10,
        8..=10 => 20,
        _ => 1,
    };
    if next(100) <= chance {
        WindowAttempt::Success
    } else {
        WindowAttempt::Struggle
    }
}

/// zombie.characters.IsoGameCharacter.exertForForcing: raw amount passed to IsoGameCharacter.exert.
pub fn open_window_exertion(fitness: i32) -> f32 {
    match fitness {
        0 => 0.011,
        1 => 0.01,
        2 => 0.009,
        3 => 0.008,
        4 => 0.007,
        5 => 0.006,
        6 => 0.005,
        7 => 0.004,
        8 => 0.003,
        9 => 0.0025,
        10 => 0.002,
        _ => 0.012,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_remaining_glass_rolls_for_traversal_injury() {
        assert!(!climb_window_scratches(false, |_| panic!(
            "clean window roll"
        )));
        assert!(climb_window_scratches(true, |n| {
            assert_eq!(n, 2);
            0
        }));
        assert!(!climb_window_scratches(true, |n| {
            assert_eq!(n, 2);
            1
        }));
    }

    #[test]
    fn wooden_barricade_and_curtain_durations() {
        assert_eq!(WindowAuxAction::RemoveGlass.duration(10, true), 100.0);
        assert_eq!(WindowAuxAction::AddSheet.duration(10, true), 50.0);
        assert_eq!(WindowAuxAction::RemoveSheet.duration(10, true), 50.0);
        assert_eq!(
            WindowAuxAction::Barricade { plank_health: 1000 }.duration(10, true),
            30.0
        );
        assert_eq!(
            WindowAuxAction::Unbarricade {
                crowbar: true,
                high: true
            }
            .duration(10, true),
            130.0
        );
    }

    #[test]
    fn locked_attempt_preserves_short_circuit_draws() {
        let cases: &[(i32, bool, &[i32], WindowAttempt)] = &[
            (8, false, &[9], WindowAttempt::BreakLock),
            (8, true, &[9, 19], WindowAttempt::Success),
            (8, false, &[10, 20], WindowAttempt::Success),
            (8, false, &[10, 21], WindowAttempt::Struggle),
            (6, false, &[10, 9], WindowAttempt::Success),
            (4, false, &[10, 5], WindowAttempt::Success),
            (2, false, &[10, 3], WindowAttempt::Success),
            (1, false, &[10, 1], WindowAttempt::Success),
        ];
        for &(strength, burglar, draws, expected) in cases {
            let mut draws = draws.iter().copied();
            assert_eq!(
                open_window_attempt(strength, burglar, true, false, true, |bound| {
                    assert_eq!(bound, 100);
                    draws.next().expect("unexpected draw")
                }),
                expected
            );
            assert_eq!(draws.next(), None);
        }
    }

    #[test]
    fn inside_and_permanent_do_not_roll() {
        assert_eq!(
            open_window_start(true, false, false),
            WindowAttempt::Success
        );
        assert_eq!(
            open_window_start(true, true, false),
            WindowAttempt::Struggle
        );
        assert_eq!(
            open_window_attempt(5, false, true, false, false, |_| panic!("inside draw")),
            WindowAttempt::Success
        );
        assert_eq!(
            open_window_attempt(5, false, false, true, true, |_| panic!("permanent draw")),
            WindowAttempt::Fail
        );
    }
}
