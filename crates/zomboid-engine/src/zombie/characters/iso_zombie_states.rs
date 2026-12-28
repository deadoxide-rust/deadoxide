//! The AI states a zombie's action states map to: `IsoZombie.initializeStates` (the crawling and the other branch)
//! registers a `State` for each lower-cased action state name; a name that is not registered gets the machine's default
//! state, `ZombieIdleState` (`StateMachineComponent.actionStateChanged`: `tryGetAIState(name)`, else `defaultState`).
use super::iso_zombie::ZombieState;

/// `registerAIState(name, State.instance())` of `IsoZombie.initializeStates` for a zombie that does not crawl:
/// (lower-case action state name, class name of the state).
pub const REGISTERED_AI_STATES: [(&str, &str); 88] = [
    ("idle", "ZombieIdleState"),
    ("attack-network", "AttackNetworkState"),
    ("attackvehicle-network", "GenericDefaultState"),
    ("fakedead-attack-network", "GenericDefaultState"),
    ("lunge-network", "LungeNetworkState"),
    ("walktoward-network", "WalkTowardNetworkState"),
    (
        "corpsethrownoutwindow-onback",
        "GrappledThrownOutWindowState",
    ),
    (
        "corpsethrownoutwindow-onfront",
        "GrappledThrownOutWindowState",
    ),
    (
        "corpsethrownoverfence-onback",
        "GrappledThrownOverFenceState",
    ),
    (
        "corpsethrownoverfence-onfront",
        "GrappledThrownOverFenceState",
    ),
    (
        "corpsethrownintocontainer-onback",
        "GrappledThrownIntoContainerState",
    ),
    (
        "corpsethrownintocontainer-onfront",
        "GrappledThrownIntoContainerState",
    ),
    ("attack", "AttackState"),
    ("attackvehicle", "AttackVehicleState"),
    ("bumped", "BumpedState"),
    ("climbfence", "ClimbOverFenceState"),
    ("climbwindow", "ClimbThroughWindowState"),
    ("eatbody", "ZombieEatBodyState"),
    ("falldown", "ZombieFallDownState"),
    ("vehiclecollision-falldown", "ZombieFallDownState"),
    ("vehiclecollision-ragdoll", "ZombieFallDownState"),
    ("falldown-eatingbody", "ZombieFallDownState"),
    ("falldown-knifedeath", "ZombieFallDownState"),
    ("falldown-knifedeath-ragdoll", "ZombieFallDownState"),
    ("falldown-onknees", "ZombieFallDownState"),
    ("falldown-whilesitting", "ZombieFallDownState"),
    ("falldown-headleft", "ZombieFallDownState"),
    ("falldown-headright", "ZombieFallDownState"),
    ("falldown-headtop", "ZombieFallDownState"),
    ("falldown-speardeath", "ZombieFallDownState"),
    ("falldown-speardeath-ragdoll", "ZombieFallDownState"),
    ("falldown-speardeath1", "ZombieFallDownState"),
    ("falldown-speardeath2", "ZombieFallDownState"),
    ("falldown-uppercut", "ZombieFallDownState"),
    ("falldown-ragdoll", "ZombieFallDownState"),
    ("falling", "ZombieFallingState"),
    ("face-target", "ZombieFaceTargetState"),
    ("fakedead", "FakeDeadZombieState"),
    ("fakedead-attack", "FakeDeadAttackState"),
    ("getdown", "ZombieGetDownState"),
    ("getup", "ZombieGetUpState"),
    ("getup-fromonback", "ZombieGetUpState"),
    ("getup-fromonfront", "ZombieGetUpState"),
    ("getup-fromsitting", "ZombieGetUpState"),
    ("hitreaction", "ZombieHitReactionState"),
    ("hitreaction-fencewindow", "ZombieHitReactionState"),
    ("hitreaction-knockeddown", "ZombieHitReactionState"),
    ("hitreaction-ragdoll", "ZombieHitReactionState"),
    ("hitreaction-shothead-bwd", "ZombieFallDownState"),
    ("hitreaction-shothead-bwd-ragdoll", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd-ragdoll", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd02", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd02-ragdoll", "ZombieFallDownState"),
    ("hitreaction-onfloor", "ZombieHitReactionState"),
    ("hitreaction-gettingup", "ZombieHitReactionState"),
    ("hitreaction-whilesitting", "ZombieHitReactionState"),
    ("hitreaction-hit", "ZombieHitReactionState"),
    ("idle", "ZombieIdleState"),
    ("lunge", "LungeState"),
    ("onground", "ZombieOnGroundState"),
    ("falldown-ragdoll", "ZombieFallDownState"),
    ("onground-ragdoll", "ZombieRagdollOnGroundState"),
    ("pathfind", "PathFindState"),
    ("sitting", "ZombieSittingState"),
    ("staggerback", "StaggerBackState"),
    ("staggerback-knockeddown", "StaggerBackState"),
    ("staggerback-ragdoll", "StaggerBackState"),
    ("staggerback-knockeddown-ragdoll", "StaggerBackState"),
    ("knockeddown-headleft", "ZombieFallDownState"),
    ("knockeddown-headright", "ZombieFallDownState"),
    ("knockeddown-headtop", "ZombieFallDownState"),
    ("knockeddown-shotchestl", "ZombieFallDownState"),
    ("knockeddown-shotchestr", "ZombieFallDownState"),
    ("knockeddown-shotlegl", "ZombieFallDownState"),
    ("knockeddown-shotlegr", "ZombieFallDownState"),
    ("knockeddown-shotshoulderl", "ZombieFallDownState"),
    ("knockeddown-shotshoulderr", "ZombieFallDownState"),
    ("knockeddown-uppercut", "ZombieFallDownState"),
    ("vehiclecollision", "VehicleCollisionState"),
    ("vehiclecollision-staggerback", "StaggerBackState"),
    (
        "vehiclecollision-bumped",
        "VehicleCollisionMinorStaggerState",
    ),
    ("vehiclecollision-onground", "VehicleCollisionOnGroundState"),
    (
        "vehiclecollision-onground-dead",
        "VehicleCollisionOnGroundState",
    ),
    ("thump", "ThumpState"),
    ("turnalerted", "ZombieTurnAlerted"),
    ("walktoward", "WalkTowardState"),
    ("grappled", "GenericDefaultState"),
];

/// The first twelve registrations of `initializeStates` are common to both branches; the crawler branch then registers
/// these (lower-case action state name, class name).
pub const CRAWLER_AI_STATES: [(&str, &str); 30] = [
    ("attack", "AttackState"),
    ("fakedead", "FakeDeadZombieState"),
    ("fakedead-attack", "FakeDeadAttackState"),
    ("getup", "ZombieGetUpFromCrawlState"),
    ("hitreaction", "ZombieHitReactionState"),
    ("hitreaction-fencewindow", "ZombieHitReactionState"),
    ("hitreaction-knockeddown", "ZombieHitReactionState"),
    ("hitreaction-ragdoll", "ZombieHitReactionState"),
    ("hitreaction-shothead-bwd", "ZombieFallDownState"),
    ("hitreaction-shothead-bwd-ragdoll", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd-ragdoll", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd02", "ZombieFallDownState"),
    ("hitreaction-shothead-fwd02-ragdoll", "ZombieFallDownState"),
    ("hitreaction-onfloor", "ZombieHitReactionState"),
    ("hitreaction-gettingup", "ZombieHitReactionState"),
    ("hitreaction-whilesitting", "ZombieHitReactionState"),
    ("hitreaction-hit", "ZombieHitReactionState"),
    ("onground", "ZombieOnGroundState"),
    ("falldown-ragdoll", "ZombieRagdollOnGroundState"),
    ("pathfind", "PathFindState"),
    ("reanimate", "ZombieReanimateState"),
    ("staggerback", "StaggerBackState"),
    ("staggerback-knockeddown", "StaggerBackState"),
    ("staggerback-ragdoll", "StaggerBackState"),
    ("staggerback-knockeddown-ragdoll", "StaggerBackState"),
    ("vehiclecollision-staggerback", "StaggerBackState"),
    ("thump", "ThumpState"),
    ("turn", "CrawlingZombieTurnState"),
    ("walktoward", "WalkTowardState"),
];

/// The AI state the action state `root` selects, in the table `initializeStates` registered last (`crawler`: the crawling
/// branch). `Err` for a registered state whose class is not ported.
pub fn ai_state_for(root: &str, crawler: bool) -> Result<ZombieState, String> {
    // StateMachineComponent.actionStateChanged: `aiState == null` -> `defaultState` (the constructor's; only `IsoZombie.load`
    // makes it ZombieIdleState)
    Ok(registered_ai_state(root, crawler)?.unwrap_or(ZombieState::GenericDefault))
}

/// StateMachineComponent.getAiStateFromActionState: None for an action state nothing registered.
pub fn registered_ai_state(root: &str, crawler: bool) -> Result<Option<ZombieState>, String> {
    let lower = root.to_lowercase();
    let found = if crawler {
        // the common registrations are a subset of the original list that a crawler's action group never reaches except
        // `idle`; look in the crawler list first, then the shared names
        CRAWLER_AI_STATES
            .iter()
            .find(|(n, _)| *n == lower)
            .or_else(|| REGISTERED_AI_STATES[..12].iter().find(|(n, _)| *n == lower))
    } else {
        REGISTERED_AI_STATES.iter().find(|(n, _)| *n == lower)
    };
    let Some((_, class)) = found else {
        return Ok(None);
    };
    let state = match *class {
        "GenericDefaultState" => Ok(ZombieState::GenericDefault),
        "ZombieIdleState" => Ok(ZombieState::Idle),
        "PathFindState" => Ok(ZombieState::PathFind),
        "LungeState" => Ok(ZombieState::Lunge),
        "AttackState" => Ok(ZombieState::Attack),
        "ZombieFaceTargetState" => Ok(ZombieState::FaceTarget),
        "WalkTowardState" => Ok(ZombieState::WalkToward),
        "ZombieTurnAlerted" => Ok(ZombieState::TurnAlerted),
        "StaggerBackState" => Ok(ZombieState::StaggerBack),
        "ZombieFallDownState" => Ok(ZombieState::FallDown),
        "ZombieOnGroundState" => Ok(ZombieState::OnGround),
        "ZombieGetUpState" => Ok(ZombieState::GetUp),
        "ZombieHitReactionState" if lower=="hitreaction-onfloor" => Ok(ZombieState::FloorHitReaction),
        "ZombieHitReactionState" if matches!(lower.as_str(),"hitreaction"|"hitreaction-ragdoll"|"hitreaction-fencewindow"|"hitreaction-hit"|"hitreaction-gettingup"|"hitreaction-whilesitting"|"hitreaction-knockeddown") => Ok(ZombieState::HitReaction),
        "ZombieReanimateState" => Ok(ZombieState::Reanimate),
        "CrawlingZombieTurnState" => Ok(ZombieState::CrawlingTurn),
        "ThumpState" => Ok(ZombieState::Thump),
        "ClimbOverFenceState" => Ok(ZombieState::ClimbFence),
        "ClimbThroughWindowState" => Ok(ZombieState::ClimbWindow),
        "GrappledThrownOverFenceState" => Ok(ZombieState::ThrownOverFence),
        "GrappledThrownOutWindowState" => Ok(ZombieState::ThrownOutWindow),
        "GrappledThrownIntoContainerState" => Ok(ZombieState::ThrownIntoContainer),
        "BumpedState" => Ok(ZombieState::Bumped),
        "ZombieEatBodyState" => Ok(ZombieState::EatBody),
        "ZombieSittingState" => Ok(ZombieState::Sitting),
        "ZombieRagdollOnGroundState" => Ok(ZombieState::RagdollOnGround),
        "ZombieFallingState" => Ok(ZombieState::Falling),
        "FakeDeadZombieState" => Ok(ZombieState::FakeDead),
        "FakeDeadAttackState" => Ok(ZombieState::FakeDeadAttack),
        "VehicleCollisionState" => Ok(ZombieState::VehicleCollision),
        "VehicleCollisionMinorStaggerState" => Ok(ZombieState::VehicleCollisionMinorStagger),
        "VehicleCollisionOnGroundState" => Ok(ZombieState::VehicleCollisionOnGround),
        other => Err(format!(
            "IsoZombie.actionStateChanged: the AI state {other} of action state '{root}' is not ported"
        )),
    };
    state.map(Some)
}

#[cfg(test)]
mod grappled_tests {
    use super::*;

    /// IsoZombie.initializeStates registers `grappled` with the state that does nothing: a dragged corpse must not stop.
    #[test]
    fn a_grappled_body_has_its_state() {
        assert_eq!(
            registered_ai_state("grappled", false),
            Ok(Some(ZombieState::GenericDefault))
        );
    }
}
