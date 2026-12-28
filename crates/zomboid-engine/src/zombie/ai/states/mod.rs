//! Package `zombie.ai.states`: the states a single-player zombie passes through with a target or a wander goal.
//! `ZombieIdleState` lives with the zombie (`characters::iso_zombie`, extended for the single-player game).
//! Ported and proven by `sh tools/oracle.sh zombieai`: `PathFindState`, `LungeState`, `AttackState`,
//! `ZombieFaceTargetState`, `WalkTowardState`; later stages added the hit states, `ThumpState`, the climbs, `BumpedState`
//! and (`zombieattack`) the end of `AttackState` and `ZombieEatBodyState`. NOT PORTED: see `docs/COMPATIBILITY.md`.
pub mod attack_state;
pub mod lunge_state;
pub mod path_find_state;
pub mod walk_toward_state;
pub mod zombie_face_target_state;
pub mod zombie_hit_reaction_state;
pub mod zombie_turn_alerted;
