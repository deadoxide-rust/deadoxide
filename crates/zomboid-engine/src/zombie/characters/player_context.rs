//! Pure local-player context selection; the scene supplies square existence,
//! candidates and action dispatch. No object search or action is synthesized.
use crate::zombie::{core::math::pz_math, iso::iso_directions::IsoDirections};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextDirectionOrder {
    /// Cardinal doContextNSWE calls that pass the adjacent-square gate.
    pub front: Vec<IsoDirections>,
    /// Query only if no contextual action was appended by the front calls.
    pub corner: Option<IsoDirections>,
    /// Door/window/frame lookup only; this lookup is NOT adjacency-gated.
    /// Mark candidates appended by these queries as behind.
    pub behind: Vec<IsoDirections>,
}

/// zombie.characters.IsoPlayer.doContext and doContextNSWE: direction order
/// after the current-square/vehicle/character eligibility checks. An absent
/// current square should supply false for all adjacency queries.
pub fn context_direction_order(
    x: f32,
    y: f32,
    facing: IsoDirections,
    mut adjacent_exists: impl FnMut(IsoDirections) -> bool,
) -> Option<ContextDirectionOrder> {
    use IsoDirections::*;
    if !adjacent_exists(facing) {
        return None;
    }
    let lx = x - pz_math::fastfloor(x) as f32;
    let ly = y - pz_math::fastfloor(y) as f32;
    let ordered = match facing {
        NW => {
            if ly < lx {
                [N, W]
            } else {
                [W, N]
            }
        }
        NE => {
            if ly < 1.0 - lx {
                [N, E]
            } else {
                [E, N]
            }
        }
        SE => {
            if 1.0 - ly < 1.0 - lx {
                [S, E]
            } else {
                [E, S]
            }
        }
        SW => {
            if 1.0 - ly < lx {
                [S, W]
            } else {
                [W, S]
            }
        }
        _ => {
            return Some(ContextDirectionOrder {
                front: vec![facing],
                corner: None,
                behind: vec![facing.rot180()],
            });
        }
    };
    Some(ContextDirectionOrder {
        front: ordered
            .into_iter()
            .filter(|&dir| adjacent_exists(dir))
            .collect(),
        corner: Some(facing),
        behind: ordered.into_iter().map(IsoDirections::rot180).collect(),
    })
}

/// zombie.characters.ContextualAction.Action: declaration order and default
/// priorities. Object identity is kept by the caller at the candidate index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextAction {
    None,
    AnimalInteraction,
    ClimbOverFence,
    ClimbOverWall,
    ClimbSheetRope,
    ClimbThroughWindow,
    OpenButcherHook,
    OpenHutch,
    RestOnFurniture,
    ThrowGrappledTargetOutWindow,
    ThrowGrappledOverFence,
    ThrowGrappledIntoContainer,
    ToggleCurtain,
    ToggleDoor,
    ToggleWindow,
    ClimbLadderDown,
    ClimbLadder,
}
impl ContextAction {
    pub const ALL: [Self; 17] = [
        Self::None,
        Self::AnimalInteraction,
        Self::ClimbOverFence,
        Self::ClimbOverWall,
        Self::ClimbSheetRope,
        Self::ClimbThroughWindow,
        Self::OpenButcherHook,
        Self::OpenHutch,
        Self::RestOnFurniture,
        Self::ThrowGrappledTargetOutWindow,
        Self::ThrowGrappledOverFence,
        Self::ThrowGrappledIntoContainer,
        Self::ToggleCurtain,
        Self::ToggleDoor,
        Self::ToggleWindow,
        Self::ClimbLadderDown,
        Self::ClimbLadder,
    ];
    pub fn priority(self) -> i32 {
        match self {
            Self::None => 0,
            Self::AnimalInteraction
            | Self::OpenButcherHook
            | Self::OpenHutch
            | Self::RestOnFurniture => 90,
            _ => 100,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::AnimalInteraction => "AnimalInteraction",
            Self::ClimbOverFence => "ClimbOverFence",
            Self::ClimbOverWall => "ClimbOverWall",
            Self::ClimbSheetRope => "ClimbSheetRope",
            Self::ClimbThroughWindow => "ClimbThroughWindow",
            Self::OpenButcherHook => "OpenButcherHook",
            Self::OpenHutch => "OpenHutch",
            Self::RestOnFurniture => "RestOnFurniture",
            Self::ThrowGrappledTargetOutWindow => "ThrowGrappledTargetOutWindow",
            Self::ThrowGrappledOverFence => "ThrowGrappledOverFence",
            Self::ThrowGrappledIntoContainer => "ThrowGrappledIntoContainer",
            Self::ToggleCurtain => "ToggleCurtain",
            Self::ToggleDoor => "ToggleDoor",
            Self::ClimbLadderDown => "ClimbLadderDown",
            Self::ClimbLadder => "ClimbLadder",
            Self::ToggleWindow => "ToggleWindow",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextCandidate {
    pub action: ContextAction,
    pub priority: i32,
    pub behind: bool,
}
impl ContextCandidate {
    /// zombie.characters.ContextualAction.alloc(Action).
    pub fn new(action: ContextAction, behind: bool) -> Self {
        Self {
            action,
            priority: action.priority(),
            behind,
        }
    }
}

/// zombie.characters.IsoPlayer.pickBestContextualAction: first strict
/// maximum in each group, then front wins equal-priority cross-group ties.
pub fn pick_best_contextual_action(candidates: &[ContextCandidate]) -> Option<usize> {
    let mut best = None;
    let mut best_behind = None;
    let mut max_priority = -1;
    let mut max_priority_behind = -1;
    for (i, ca) in candidates.iter().enumerate() {
        if ca.behind {
            if ca.priority > max_priority_behind {
                best_behind = Some(i);
                max_priority_behind = ca.priority;
            }
        } else if ca.priority > max_priority {
            best = Some(i);
            max_priority = ca.priority;
        }
    }
    if best.is_none() || max_priority_behind > max_priority {
        best_behind
    } else {
        best
    }
}

/// IsoPlayer.doContextWindow: intact, unbarricaded ordinary window without
/// Shift or grappling. Geometry supplies canClimbThrough. A permanent lock
/// prevents a held-key open request, but not a short-press struggle.
pub fn intact_window_context(
    open: bool,
    permanent: bool,
    time_pressed_context: f32,
    can_climb: bool,
) -> Option<ContextAction> {
    if time_pressed_context >= 0.5 {
        if can_climb {
            Some(ContextAction::ClimbThroughWindow)
        } else if !permanent && !open {
            Some(ContextAction::ToggleWindow)
        } else {
            None
        }
    } else {
        Some(ContextAction::ToggleWindow)
    }
}

pub fn ordinary_window_context(
    open: bool,
    time_pressed_context: f32,
    can_climb: bool,
) -> Option<ContextAction> {
    intact_window_context(open, false, time_pressed_context, can_climb)
}

/// zombie.characters.IsoPlayer.clearUseKeyVariables/updateUseKey.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContextKey {
    pub time_pressed_context: f32,
    pub press_context: bool,
}
impl ContextKey {
    pub fn clear(&mut self) {
        self.press_context = false;
        self.time_pressed_context = 0.0;
    }
    /// `down` is the sampled isInteractButtonDown, not an edge. Real seconds
    /// are GameTime.getRealworldSecondsSinceLastUpdate (not world time).
    /// `local_nonserver` gates the entire update; `allow_pending` combines
    /// text-entry/Lua-key/grapple-throw cancellation predicates. A failed
    /// action while held is retried; a successful action clears both fields.
    pub fn update(
        &mut self,
        down: bool,
        real_seconds: f32,
        local_nonserver: bool,
        allow_pending: bool,
        action: impl FnOnce(f32) -> bool,
    ) -> bool {
        if !local_nonserver {
            return false;
        }
        self.time_pressed_context += real_seconds;
        if down && self.time_pressed_context < 0.5 {
            self.press_context = true;
        } else {
            if !allow_pending {
                self.press_context = false;
            }
            if self.press_context && action(self.time_pressed_context) {
                self.clear();
                return true;
            }
            if !down {
                self.clear();
            }
        }
        false
    }
}

/// zombie.characters.IsoPlayer.doContext: OnContextKey duration argument.
pub fn context_press_milliseconds(seconds: f32) -> i32 {
    pz_math::fastfloor(seconds * 1000.0)
}
