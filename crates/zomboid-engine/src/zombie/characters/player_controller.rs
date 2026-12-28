//! The local player's standing, unarmed keyboard locomotion graph. This is deliberately a
//! staged controller rather than IsoPlayer.update(): scene collision and the unported gameplay
//! subsystems are not replaced by velocity constants.
use std::rc::Rc;

use super::action::{
    action_context::ActionContext,
    action_group::{ActionGroup, ActionGroups},
};
use super::body_damage::body_update::sickness_from_corpses_rate;
use super::live_body::{BodyActivity, BodyFacts, LiveBody};
use super::player_collision::{
    bump_fall_bound, bump_side, BumpChance, BumpSide, CharacterBump, CharacterContact, WallContact,
};
use super::player_endurance::{update_endurance, EnduranceInputs};
use super::player_gravity::update_falling;
use super::player_landing::{
    apply_landing_impact, FallDamage, FallSeverity, LandingImpact, LandingInputs,
};
use super::player_rope::{RopeClimb, RopeDirection, RopeExit, RopeStep};
use super::player_runtime::{LocalPlayer, LocalPlayerInput, MovementRateInputs, MovementStage};
use super::player_wall_climb::{WallClimb, WallClimbGloves, WallClimbInputs};
use super::player_window::{
    climb_window_scratches, open_window_attempt, open_window_exertion, open_window_start,
    WindowAttempt, WindowAuxAction, WindowMutation,
};
use super::stats::CharacterStat;
use crate::java::Random;
use crate::org::lwjgl::util::vector::matrix4f::Matrix4f;
use crate::zombie::scripting::objects::moodle_type::MoodleType;
use crate::zombie::{
    core::{
        math::pz_math,
        random::rand_abstract::RandAbstract,
        skinnedmodel::{
            advancedanimation::{
                advanced_animator::{self, AdvancedAnimator, AnimatorOwner, Env},
                anim_event::{AnimEvent, AnimEventKind},
                anim_node_asset_manager::AnimNodeAssetManager,
                animation_set::AnimationSet,
                animation_variable_reference::AnimationVariableReference,
                animation_variable_source::{AnimationVariableSlot, SlotValue},
                i_animation_variable_source::IAnimationVariableSource,
            },
            animation::{
                animation_clips::AnimationClips, animation_player::AnimationPlayer,
                animation_track::AnimationTrack, pose::SkeletonPose,
            },
            model::{
                jassimp::imported_skinned_mesh::ImportedSkinnedMesh, skinning_data::SkinningData,
            },
        },
    },
    game_time::GameTime,
    inventory::inventory_item::not_ported,
    iso::{
        iso_directions::IsoDirections,
        vector2::Vector2,
        weather::climate_manager::{ClimateManager, FLOAT_TEMPERATURE},
    },
    sandbox_options::SandboxOptions,
    zomboid_file_system::ZomboidFileSystem,
    zomboid_globals::ZomboidGlobals,
};

/// Immutable shared asset data. The graph, blend fields and transitions are the original
/// media/actiongroups/player and media/AnimSets/player, not a four-clip substitute.
pub struct PlayerLocomotionAssets {
    pub action_group: Rc<ActionGroup>,
    pub animation_set: Rc<AnimationSet>,
    pub clips: Rc<AnimationClips>,
    pub motion_scale: f32,
    pub rotation_scale: f32,
    globals: ZomboidGlobals,
    end_regen: i32,
    sandbox: SandboxOptions,
}

impl PlayerLocomotionAssets {
    pub fn load(fs: &ZomboidFileSystem) -> Result<Self, String> {
        Self::load_with_set(fs, Self::load_animation_set(fs)?)
    }

    /// `media/AnimSets/player`: half of what `load` takes, in plain data another thread can make.
    pub fn load_animation_set(fs: &ZomboidFileSystem) -> Result<AnimationSet, String> {
        AnimationSet::load("player", fs, &mut AnimNodeAssetManager::default())
    }

    /// `load` over the `load_animation_set` of the same files.
    pub fn load_with_set(
        fs: &ZomboidFileSystem,
        animation_set: AnimationSet,
    ) -> Result<Self, String> {
        let mut groups = ActionGroups::default();
        let action_group = groups.get_action_group_rc(fs, "player");
        let animation_set = Rc::new(animation_set);
        let clips = AnimationClips::shared_with_keyframes(fs, "Human")?;
        let (motion_scale, rotation_scale) = advanced_animator::load_defaults(fs)?;
        for name in [
            "idle",
            "movement",
            "run",
            "sprint",
            "aim",
            "strafe",
            "aim-strafe",
            "aim-sneak",
            "climbfence",
            "climbwall",
            "climbrope",
            "climbdownrope",
            "openwindow",
            "closewindow",
            "climbwindow",
            "smashwindow",
            "actions",
            "slowidleblend",
            "bumped",
            "bumped-bump",
            "collide",
            "getup",
            "falling",
            "knockeddown",
            "onground",
            "hitreaction",
            "hitreaction-bite",
            "hitreaction-bitegeneric",
            "hitreaction-crawlerbite",
            "hitreaction-enddeath",
            "falldown",
            "fitness",
            "fishing",
        ] {
            if !action_group.state_lookup.contains_key(name) || !animation_set.contains_state(name)
            {
                return Err(format!("missing player action/animation state {name}"));
            }
        }
        if clips.skinning_data().is_none() || clips.skinned_mesh().is_none() {
            return Err("Human animation mesh has no skeleton or mesh".into());
        }
        // IsoGameCharacter.onAnimPlayerCreated binds the counter-rotation bone by this name.
        // Refuse a mismatched imported skeleton before the first deferred-rotation track.
        if clips.bone_index("Bip01").is_none() {
            return Err("Human skeleton has no Bip01 counter-rotation bone".into());
        }
        let globals = ZomboidGlobals::load_from_game(fs.base())?;
        // Same constructor preset as the current scene. Save sandbox restoration is not yet wired.
        let mut sandbox = SandboxOptions::new();
        let preset = crate::vfs::read(&fs.open_path("media/lua/shared/Sandbox/Apocalypse.lua"))
            .map_err(|e| format!("Apocalypse sandbox preset: {e}"))?;
        sandbox.load_game_file(&String::from_utf8_lossy(&preset));
        let end_regen = sandbox
            .get_int("EndRegen")
            .ok_or("missing EndRegen sandbox option")?;
        Ok(Self {
            action_group,
            animation_set,
            clips,
            motion_scale,
            rotation_scale,
            globals,
            end_regen,
            sandbox,
        })
    }

    /// Import, on a thread, the clips of the states the movement keys and aiming lead to (`AnimationClips::preload`); the
    /// other states' clips are imported when they first play.
    pub fn preload_movement_clips(&self) -> std::io::Result<()> {
        let mut names = Vec::new();
        for state in [
            "idle", "movement", "run", "sprint", "turning", "aim", "strafe",
        ] {
            for n in (self.animation_set.states.get(state)).map_or(&[][..], |s| &s.nodes) {
                names.push(n.anim_name.as_str());
                names.extend(n.alternate_anims.iter().map(String::as_str));
                names.extend(n.blends2d.iter().map(|b| b.anim_name.as_str()));
                names.extend(n.transitions.iter().filter_map(|t| t.anim_name.as_deref()));
            }
        }
        self.clips.preload(&names)
    }

    pub fn skinning(&self) -> &SkinningData {
        self.clips
            .skinning_data()
            .expect("validated Human skeleton")
    }

    pub fn mesh(&self) -> &ImportedSkinnedMesh {
        self.clips.skinned_mesh().expect("validated Human mesh")
    }

    pub fn inventory_sandbox(&self) -> &SandboxOptions {
        &self.sandbox
    }

    /// `BodyDamage.getSicknessFromCorpsesRate(corpseCount) > ZomboidGlobals.foodSicknessDecrease`, the corpses that draw
    /// flies in zombie.FliesSound. None when the sandbox's DecayingCorpseHealthImpact turns FliesSound.update off.
    pub fn corpses_draw_flies(&self, corpse_count: i32) -> Option<bool> {
        let impact = self.sandbox.get_int("DecayingCorpseHealthImpact")?;
        let decrease = self.globals.field("foodSicknessDecrease");
        let rate = sickness_from_corpses_rate(impact, decrease, corpse_count);
        (impact != 1).then_some(f64::from(rate) > decrease)
    }

    pub fn equipped_encumbrance_multiplier(&self) -> f64 {
        self.globals.field("equippedOrWornEncumbranceMultiplier")
    }
}

/// Values from the same GameTime tick. Real seconds drive slowTimer; animation_delta
/// is getAnimationTimeDelta (the visible player does not skip animation frames).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerFrameTime {
    pub multiplier: f32,
    pub thirty_fps_multiplier: f32,
    pub real_seconds: f32,
    pub animation_delta: f32,
    pub delta_minutes_per_day: f32,
    /// getGameWorldSecondsSinceLastUpdate
    pub world_seconds: f32,
}

impl PlayerFrameTime {
    pub fn from_game_time(time: &GameTime, real_seconds: f32) -> Self {
        Self {
            multiplier: time.get_multiplier(),
            thirty_fps_multiplier: time.get_thirty_fps_multiplier(),
            real_seconds,
            animation_delta: time.get_time_delta(),
            delta_minutes_per_day: time.get_delta_minutes_per_day(),
            world_seconds: time.get_game_world_seconds_since_last_update(),
        }
    }

    fn validate(self) -> Result<(), String> {
        if [
            self.multiplier,
            self.thirty_fps_multiplier,
            self.real_seconds,
            self.animation_delta,
            self.delta_minutes_per_day,
        ]
        .iter()
        .any(|x| !x.is_finite() || *x < 0.0)
        {
            return Err("invalid player frame time".into());
        }
        Ok(())
    }
}

/// Sound output from the real Footstep event. This controller uses the no-FMOD
/// (DummyCharacterSoundEmitter) branch; the world-sound Rand.Next(2) still happens.
/// A caller can dispatch the corresponding audio and AI noise; enabling the live FMOD
/// emitter would additionally require its random-clip and playback-state lifecycle.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerFootstep {
    pub kind: String,
    pub position: (i32, i32, i32),
    pub volume: f32,
    /// Some(radius) is the WorldSoundManager.addSound call (volume and radius are both radius).
    pub world_sound_radius: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AiState {
    Idle,
    Movement,
    Aim,
    Strafe,
    ClimbFence,
    ClimbWall,
    ClimbRope,
    ClimbDownRope,
    OpenWindow,
    CloseWindow,
    ClimbWindow,
    SmashWindow,
    Shove,
    Stomp,
    WindowAux,
    SlowIdleBlend,
    Bumped,
    CollideWall,
    GetUp,
    Falling,
    FallDown,
    KnockedDown,
    OnGround,
    HitReaction,
    /// PlayerHitReactionPVPState as the root state: a second blast during the reaction to the first
    HitReactionPvp,
    Fitness,
    SitOnGround,
    Fishing,
    /// its work is the session's (lua::force_open)
    ForceOpen,
    /// PlayerSitOnFurnitureState
    SitOnFurniture,
    /// SwipeStatePlayer as the root state: a click from standing or walking, before the aim began
    Swipe,
    /// SwipeStatePlayer as the root state `pickUpBody`: the frame a corpse is grabbed
    PickUpBody,
    /// PlayerDraggingCorpse
    DraggingCorpse,
}

impl AiState {
    fn ignores_movement(self) -> bool {
        matches!(
            self,
            Self::ClimbFence
                | Self::ClimbWall
                | Self::ClimbRope
                | Self::ClimbDownRope
                | Self::OpenWindow
                | Self::CloseWindow
                | Self::ClimbWindow
                | Self::SmashWindow
                | Self::CollideWall
                | Self::GetUp
                | Self::FallDown
                | Self::KnockedDown
                | Self::OnGround
                | Self::HitReaction
                | Self::Fitness
                | Self::ForceOpen
        )
    }
    fn is_rope(self) -> bool {
        matches!(self, Self::ClimbRope | Self::ClimbDownRope)
    }
    fn is_window(self) -> bool {
        matches!(
            self,
            Self::OpenWindow | Self::CloseWindow | Self::ClimbWindow | Self::SmashWindow
        )
    }
    fn is_collision_reaction(self) -> bool {
        matches!(
            self,
            Self::Bumped
                | Self::CollideWall
                | Self::GetUp
                | Self::Falling
                | Self::FallDown
                | Self::KnockedDown
                | Self::OnGround
        )
    }
}

/// The shove's action states: each is SwipeStatePlayer (`IsoPlayer.registerAIStates`), over the walk as a sub-state.
fn is_shove_state(name: &str) -> bool {
    ["shove", "shoveAim", "shoveWithFirearm", "shoveWithHandgun"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(name))
}

/// zombie.seating.SeatingManager.getTotalDeferredMovement of the nodes `SitOnFurnitureFront`, `Left` and `Right`; None
/// without the clips (a set made by a test).
fn seat_steps(assets: &PlayerLocomotionAssets) -> Result<Option<[[f32; 2]; 3]>, String> {
    let Some(state) = assets.animation_set.states.get("sitonfurniture") else {
        return Ok(None);
    };
    let mut steps = [[0.0f32; 2]; 3];
    for (step, side) in steps.iter_mut().zip(["Front", "Left", "Right"]) {
        let name = format!("SitOnFurniture{side}");
        let mut nodes = state.nodes.iter();
        let Some(node) = nodes.find(|n| n.name.eq_ignore_ascii_case(&name)) else {
            return Ok(None);
        };
        let clip = assets.clips.get_full(&node.anim_name)?;
        let bone = assets.clips.bone_index(node.get_deferred_bone_name());
        let (Some(clip), Some(bone)) = (clip, bone) else {
            return Ok(None);
        };
        let frames = clip.get_bone_frames_at(bone as usize);
        let (Some(first), Some(last)) = (frames.first(), frames.last()) else {
            return Ok(None);
        };
        // getDeferredMovement
        let of = |p: &crate::org::lwjgl::util::vector::vector3f::Vector3f| {
            if node.deferred_bone_axis
                == Some(crate::zombie::core::skinnedmodel::animation::bone_axis::BoneAxis::Y)
            {
                [p.x, -p.z]
            } else {
                [p.x, p.y]
            }
        };
        let (Some(a), Some(b)) = (&first.position, &last.position) else {
            return Ok(None);
        };
        let (a, b) = (of(a), of(b));
        *step = [b[0] - a[0], b[1] - a[1]];
    }
    Ok(Some(steps))
}

fn ai_state_for(root: &str) -> Result<AiState, String> {
    match root.to_ascii_lowercase().as_str() {
        "idle" => Ok(AiState::Idle),
        "movement" | "run" | "sprint" => Ok(AiState::Movement),
        "aim" | "aim-sneak" => Ok(AiState::Aim),
        "strafe" | "aim-strafe" => Ok(AiState::Strafe),
        "climbfence" => Ok(AiState::ClimbFence),
        "climbwall" => Ok(AiState::ClimbWall),
        "climbrope" => Ok(AiState::ClimbRope),
        "climbdownrope" => Ok(AiState::ClimbDownRope),
        "openwindow" => Ok(AiState::OpenWindow),
        "closewindow" => Ok(AiState::CloseWindow),
        "climbwindow" => Ok(AiState::ClimbWindow),
        "smashwindow" => Ok(AiState::SmashWindow),
        "shove" | "shovewithfirearm" | "shovewithhandgun" => Ok(AiState::Shove),
        "melee" | "ranged" | "shoveaim" => Ok(AiState::Swipe),
        "pickupbody" => Ok(AiState::PickUpBody),
        // IsoPlayer.registerAIStates leaves it out: the group's default state
        "dropbodyandrun" => Ok(AiState::Idle),
        body if [
            "pickupbody-",
            "draggingbody-",
            "laydownbody-",
            "throwbody",
            "grabcorpsefromcontainer",
        ]
        .iter()
        .any(|p| body.starts_with(p)) =>
        {
            Ok(AiState::DraggingCorpse)
        }
        "stomp" => Ok(AiState::Stomp),
        "slowidleblend" => Ok(AiState::SlowIdleBlend),
        "bumped" | "bumped-bump" => Ok(AiState::Bumped),
        "collide" => Ok(AiState::CollideWall),
        "getup" => Ok(AiState::GetUp),
        "falling" => Ok(AiState::Falling),
        "falldown" => Ok(AiState::FallDown),
        "knockeddown" => Ok(AiState::KnockedDown),
        "onground" => Ok(AiState::OnGround),
        "fitness" => Ok(AiState::Fitness),
        "fishing" => Ok(AiState::Fishing),
        "forceopendoorleft" | "forceopendoorright" | "forceopengaragedoor" | "forceopenwindow" => {
            Ok(AiState::ForceOpen)
        }
        "sitonfurniture" => Ok(AiState::SitOnFurniture),
        "sitonground" | "sitonground-sitting" | "sitonground-sitting-warmhands" => {
            Ok(AiState::SitOnGround)
        }
        "hitreaction"
        | "hitreaction-bite"
        | "hitreaction-bitegeneric"
        | "hitreaction-crawlerbite"
        | "hitreaction-enddeath" => Ok(AiState::HitReaction),
        "hitreaction-hit" | "hitreactionpvp" => Ok(AiState::HitReactionPvp),
        _ => Err(not_ported(&format!("player AI state {root}"))),
    }
}

type Square = (i32, i32, i32);

/// ClimbOverFenceState.setParams for the checked local, ordinary low-fence
/// success branch. The scene owns object/standability/rope checks.
#[derive(Clone, Copy, Debug)]
struct LowFenceClimb {
    start: Square,
    end: Square,
    dir: IsoDirections,
    event_reported: bool,
    started: bool,
    finished: bool,
    voice_played: bool,
    vault_run: bool,
    vault_sprint: bool,
    vault_fall: bool,
    to_rope: bool,
}

impl LowFenceClimb {
    fn new(start: Square, end: Square) -> Result<Self, String> {
        let dir = match (
            end.0.checked_sub(start.0),
            end.1.checked_sub(start.1),
            end.2 == start.2,
        ) {
            (Some(0), Some(-1), true) => IsoDirections::N,
            (Some(0), Some(1), true) => IsoDirections::S,
            (Some(-1), Some(0), true) => IsoDirections::W,
            (Some(1), Some(0), true) => IsoDirections::E,
            _ => return Err("low fence requires cardinal same-level adjacent squares".into()),
        };
        Ok(Self {
            start,
            end,
            dir,
            event_reported: false,
            started: false,
            finished: false,
            voice_played: false,
            vault_run: false,
            vault_sprint: false,
            vault_fall: false,
            to_rope: false,
        })
    }

    fn enter_vault(
        &mut self,
        player: &mut LocalPlayer,
        running_endurance_reduce: f64,
        rand: &mut RandAbstract<Random>,
    ) {
        // ClimbOverFenceState.enter and shouldFallAfterVaultOver.
        if !self.vault_run && !self.vault_sprint {
            return;
        }
        player.stats.remove(
            CharacterStat::Endurance,
            (running_endurance_reduce * if self.vault_run { 300.0 } else { 700.0 }) as f32,
        );
        let mut chance = if self.vault_sprint && !self.vault_run {
            10.0
        } else {
            0.0
        };
        chance += (player.moodles.get_moodle_level(MoodleType::Endurance) * 10) as f32;
        chance += (player.moodles.get_moodle_level(MoodleType::Drunk) * 10) as f32;
        chance += (player.moodles.get_moodle_level(MoodleType::HeavyLoad) * 13) as f32;
        chance += (player.moodles.get_moodle_level(MoodleType::Pain) * 5) as f32;
        let pain = player.body_damage.body_parts[7].get_additional_pain(true);
        if pain > 20.0 {
            chance += (pain - 20.0) / 10.0;
        }
        if player.has_trait("Clumsy") {
            chance += 10.0;
        }
        if player.has_trait("Graceful") {
            chance -= 10.0;
        }
        // The original checks Very Underweight twice, not Underweight.
        if player.has_trait("Very Underweight") {
            chance += 20.0;
            chance += 10.0;
        }
        if player.has_trait("Obese") {
            chance += 20.0;
        }
        if player.has_trait("Overweight") {
            chance += 10.0;
        }
        chance -= player.perk_level("Fitness") as f32;
        self.vault_fall = (rand.next(100) as f32) < chance;
    }

    /// ClimbOverFenceState.execute: preserve the consumed root in next,
    /// except for the explicit transverse clamp and along-axis slide.
    fn execute(
        &self,
        player: &mut LocalPlayer,
        thirty_fps_multiplier: f32,
    ) -> Result<([f32; 2], [f32; 2]), String> {
        player.base.set_forward_iso_direction(self.dir)?;
        let mut current = [player.base.moving.x, player.base.moving.y];
        let mut next = [player.next_x, player.next_y];
        let along = if matches!(self.dir, IsoDirections::N | IsoDirections::S) {
            1
        } else {
            0
        };
        let across = 1 - along;
        let end = [self.end.0 as f32, self.end.1 as f32];
        let start = [self.start.0 as f32, self.start.1 as f32];
        current[across] = current[across].clamp(end[across] + 0.05, end[across] + 1.0 - 0.05);
        next[across] = current[across];
        if self.started {
            let target = start[along]
                + if matches!(self.dir, IsoDirections::N | IsoDirections::W) {
                    -0.1
                } else {
                    1.0
                };
            if current[along].floor() != target.floor() {
                let step = 0.05 * thirty_fps_multiplier;
                let delta = target - current[along];
                current[along] += if delta > 0.0 {
                    step.min(delta)
                } else {
                    (-step).max(delta)
                };
                next[along] = current[along];
            }
        }
        player.base.moving.x = current[0];
        player.base.moving.y = current[1];
        player.next_x = next[0];
        player.next_y = next[1];
        Ok((current, next))
    }
}

/// Original adjacent object actions share the PlayerActionsState child
/// animation, but floor debris has its own scene completion identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdjacentAction {
    Window(WindowAuxAction),
    PickupFloorGlass,
}

impl AdjacentAction {
    fn animation(self) -> &'static str {
        match self {
            Self::Window(action) => action.animation(),
            Self::PickupFloorGlass => "Loot",
        }
    }
    fn metabolic_target(self) -> Option<f32> {
        match self {
            Self::Window(action) => Some(action.metabolic_target()),
            // ISPickupBrokenGlass.update only calls faceThisObject.
            Self::PickupFloorGlass => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct WindowAction {
    span: LowFenceClimb,
    counter_landing: Option<Square>,
    /// `!positioningParams.isFloor`: nothing to stand on behind the window
    fall: bool,
    counter_end: bool,
    kind: AiState,
    operating: bool,
    outcome: Option<WindowAttempt>,
    stop_after: Option<&'static str>,
    locked: bool,
    permanent: bool,
    exterior: bool,
    target_present: bool,
    smashed_it: bool,
    spawn_floor_glass: bool,
    /// SmashWindowState.VEHICLE_WINDOW: the direction to the car
    car: Option<(f32, f32)>,
    glass_remaining: bool,
    scratch_rolled: bool,
    scratch_pending: bool,
    aux: Option<AdjacentAction>,
    aux_duration: f32,
    aux_sound_started: bool,
    climb_end: bool,
    /// `ClimbWindowOutcome` back, fallback or fallfront: the climb went wrong
    climb_failed: Option<&'static str>,
    // ISOpenCloseWindow duration is one timed-action unit; climb is zero.
    action_started: bool,
    action_progress: f32,
}

impl WindowAction {
    /// The player turns to the window, or to the car
    fn face(&self, p: &mut LocalPlayer) -> Result<(), String> {
        match self.car {
            Some((x, y)) => p.base.set_forward_direction(x, y),
            None => p.base.set_forward_iso_direction(self.span.dir),
        }
    }
    fn new(start: Square, end: Square, kind: AiState) -> Result<Self, String> {
        Ok(Self::with_span(LowFenceClimb::new(start, end)?, kind))
    }
    fn with_span(span: LowFenceClimb, kind: AiState) -> Self {
        Self {
            span,
            kind,
            operating: true,
            counter_landing: None,
            fall: false,
            counter_end: false,
            outcome: None,
            stop_after: None,
            locked: false,
            permanent: false,
            exterior: false,
            target_present: true,
            smashed_it: false,
            spawn_floor_glass: false,
            car: None,
            glass_remaining: false,
            scratch_rolled: false,
            scratch_pending: false,
            aux: None,
            aux_duration: 0.0,
            aux_sound_started: false,
            climb_end: false,
            climb_failed: None,
            action_started: false,
            action_progress: 0.0,
        }
    }
    fn outcome_name(self) -> Option<&'static str> {
        match self.outcome? {
            WindowAttempt::Struggle => Some("struggle"),
            WindowAttempt::Success => Some("success"),
            WindowAttempt::Fail | WindowAttempt::BreakLock => Some("fail"),
        }
    }
    /// The variable `ClimbWindowOutcome`.
    fn climb_outcome(self) -> &'static str {
        if let Some(failed) = self.climb_failed {
            failed
        } else if self.span.to_rope {
            "rope"
        } else if self.fall {
            "fall"
        } else if self.counter_landing.is_some() {
            if self.counter_end {
                "obstacleEnd"
            } else {
                "obstacle"
            }
        } else {
            "success"
        }
    }

    /// ClimbThroughWindowState.execute, the outcomes: a zombie on the other side pushes the player back, one that
    /// bites from either side or a drunk's bad luck makes them fall.
    fn check_climb_outcome(
        &mut self,
        player: &LocalPlayer,
        zombies: &[ClimbZombie],
        before: &'static str,
        rand: &mut RandAbstract<Random>,
    ) {
        if self.climb_end || matches!(before, "fallfront" | "back" | "fallback") {
            return;
        }
        let opposite = self.span.end;
        // checkForFallingBack
        for z in zombies.iter().filter(|z| z.square == opposite) {
            self.climb_failed =
                if !z.attack_success && rand.next(5 + player.perk_level("Fitness")) != 0 {
                    Some("back")
                } else {
                    Some("fallback")
                };
        }
        // checkForFallingFront; without a floor on the other side the outcome is the rope's
        let own = player.current_square;
        if own != Some(opposite)
            && !self.span.to_rope
            && !self.fall
            && zombies
                .iter()
                .any(|z| Some(z.square) == own && z.attack_success)
        {
            self.climb_failed = Some("fallfront");
        }
        if player.moodles.get_moodle_level(MoodleType::Drunk) > 1
            && self.climb_outcome() == before
            && (rand.next(2000) as f32) < player.stats.get(CharacterStat::Intoxication)
        {
            self.climb_failed = Some(if rand.next_bool(2) {
                "fallback"
            } else {
                "fallfront"
            });
        }
    }

    /// ClimbThroughWindowState.execute: center on the opening before
    /// Started; after Started slide along the traversal axis if necessary.
    fn execute_climb(
        &mut self,
        player: &mut LocalPlayer,
        multiplier: f32,
        zombies: &[ClimbZombie],
        rand: Option<&mut RandAbstract<Random>>,
    ) -> Result<([f32; 2], [f32; 2]), String> {
        let before = self.climb_outcome();
        let f = self.span;
        player.base.set_forward_iso_direction(f.dir)?;
        let mut current = [player.base.moving.x, player.base.moving.y];
        let mut next = [player.next_x, player.next_y];
        let along = if matches!(f.dir, IsoDirections::N | IsoDirections::S) {
            1
        } else {
            0
        };
        let across = 1 - along;
        let start = [f.start.0 as f32, f.start.1 as f32];
        let step = 0.05 * multiplier;
        let axis_target = if !f.started {
            Some((across, start[across] + 0.5))
        } else if self.counter_landing.is_some() || matches!(before, "back" | "fallback") {
            None
        } else {
            let target = start[along]
                + if matches!(f.dir, IsoDirections::N | IsoDirections::W) {
                    -0.1
                } else {
                    1.0
                };
            (current[along].floor() != target.floor()).then_some((along, target))
        };
        if let Some((axis, target)) = axis_target {
            if current[axis] != target {
                current[axis] += (target - current[axis]).clamp(-step, step);
                next[axis] = current[axis];
            }
        }
        player.base.moving.x = current[0];
        player.base.moving.y = current[1];
        player.next_x = next[0];
        player.next_y = next[1];
        // ClimbThroughWindowState.execute switches on distance to the actual
        // free square; preserve the clip's deferred root on both counter phases.
        if let Some(end) = self.counter_landing {
            let dx = current[0] - (end.0 as f32 + 0.5);
            let dy = current[1] - (end.1 as f32 + 0.5);
            if dx * dx + dy * dy < 0.5625 {
                self.counter_end = true;
            }
        }
        if let Some(rand) = rand {
            self.check_climb_outcome(player, zombies, before, rand);
        }
        if f.started && self.climb_outcome() == "fall" {
            player.falling = true;
        }
        Ok((current, next))
    }
}

/// IsoGameCharacter.faceThisObject for an ordinary unattached IsoBrokenGlass.
/// DirectionFromVector runs even when the normalized offset is zero;
/// IsoDirections.fromAngle(0,0) is E. Only the second, continuous facing
/// assignment is skipped in that case.
fn face_floor_glass(player: &mut LocalPlayer, square: Square) -> Result<(), String> {
    let mut offset = Vector2::default();
    offset.set(
        square.0 as f32 + 0.5 - player.base.moving.x,
        square.1 as f32 + 0.5 - player.base.moving.y,
    );
    offset.normalize();
    player
        .base
        .set_forward_iso_direction(IsoDirections::from_angle_xy(offset.x, offset.y))?;
    if offset.get_length_squared() > 0.0 {
        player.base.set_forward_direction(offset.x, offset.y)?;
    }
    Ok(())
}

/// Variables owned by the locomotion/state-machine component, not the save record.
/// Target facts sampled by the world owner for the bounded standing attack.
#[derive(Clone, Copy, Debug)]
pub struct ShoveInitiationFacts {
    pub from_behind: bool,
    pub target_has_target: bool,
}

#[derive(Clone, Copy, Debug)]
struct ShoveAttack {
    initiate: bool,
    entered: bool,
    attacked: bool,
    critical: bool,
    anim: bool,
    slowing: bool,
}

/// A standing zombie on one of the two squares of a window, for ClimbThroughWindowState.checkForFallingBack and
/// checkForFallingFront.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClimbZombie {
    pub square: Square,
    /// Its variable `AttackOutcome` is `success`
    pub attack_success: bool,
}

/// A validated ordinary standing blunt attack from the world/inventory owner.
#[derive(Clone, Copy, Debug)]
pub struct MeleeRequest {
    pub floor_target: Option<usize>,
    pub item: usize,
    pub native_id: i32,
    pub base_speed: f32,
    pub skill: i32,
    pub speed_multiplier: f32,
    /// None means the initial target list is empty (the original Miss attack).
    pub critical_chance: Option<f32>,
    /// the target makes the attack an overhead one (a spear's, at a distance)
    pub overhead: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct MeleeContact {
    pub floor_target: Option<usize>,
    pub item: usize,
    pub native_id: i32,
    pub critical: bool,
    pub reaction: &'static str,
}
#[derive(Clone, Copy, Debug)]
struct MeleeAttack {
    request: MeleeRequest,
    initiate: bool,
    anim: bool,
    attacked: bool,
    entered: bool,
    critical: bool,
    attack_type: &'static str,
    variation: f32,
    speed: f32,
    slowing: bool,
    reaction: &'static str,
}
#[derive(Clone, Copy, Debug)]
struct StompAttack {
    target: usize,
    initiate: bool,
    entered: bool,
    anim: bool,
    attacked: bool,
}
/// Input facts from the inventory/world owner for the original ranged child.
#[derive(Clone, Copy, Debug)]
pub struct FirearmRequest {
    pub item: usize,
    pub native_id: i32,
    pub empty: bool,
    /// a script asked for the shot (IsoPlayer.DoAttack) and makes its sound itself, as ISReloadWeaponAction.attackHook
    pub by_script: bool,
    pub single_shoot_speed: f32,
    /// SwipeStatePlayer.enter's `autoShootSpeed`: the weapon's cyclicRateMultiplier
    pub auto_shoot_speed: f32,
    pub vertical_aim_angle: f32,
    pub recoil_var_y: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirearmContactKind {
    Shot,
    DryFire,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirearmContact {
    pub item: usize,
    pub native_id: i32,
    pub kind: FirearmContactKind,
}
#[derive(Clone, Copy, Debug)]
struct FirearmAttack {
    request: FirearmRequest,
    initiate: bool,
    entered: bool,
    anim: bool,
    contacted: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirearmActionKind {
    InsertMagazine,
    EjectMagazine,
    Rack,
    LoadBullets,
    UnloadBullets,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagazineActionKind {
    Load,
    Unload,
}
#[derive(Clone, Copy, Debug)]
pub struct MagazineActionRequest {
    pub item: usize,
    pub native_id: i32,
    pub kind: MagazineActionKind,
    pub reload_speed: f32,
    pub remaining: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct FirearmActionRequest {
    pub item: usize,
    pub native_id: i32,
    pub kind: FirearmActionKind,
    pub reload_type: &'static str,
    pub reload_speed: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirearmActionContactKind {
    InsertMagazine,
    EjectMagazine,
    Rack,
    InsertBullet,
    RemoveBullet,
    Finished,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirearmActionContact {
    pub item: usize,
    pub native_id: i32,
    pub kind: FirearmActionContactKind,
}
#[derive(Clone, Copy, Debug)]
struct FirearmAction {
    request: FirearmActionRequest,
    entered: bool,
    contacted: bool,
    finishing: bool,
    remaining: u32,
    load_time: f32,
}
impl FirearmAction {
    fn magazine(self) -> bool {
        matches!(
            self.request.kind,
            FirearmActionKind::LoadBullets | FirearmActionKind::UnloadBullets
        )
    }
}
/// The original AttackState reaction variable, including crawler side variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerHitReaction {
    Bite,
    BiteLeft,
    BiteRight,
    BiteDefended,
    CrawlerBite,
    CrawlerBiteLeft,
    CrawlerBiteRight,
    EndDeath,
}
impl PlayerHitReaction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bite => "Bite",
            Self::BiteLeft => "BiteLEFT",
            Self::BiteRight => "BiteRIGHT",
            Self::BiteDefended => "BiteDefended",
            Self::CrawlerBite => "CrawlerBite",
            Self::CrawlerBiteLeft => "CrawlerBiteLEFT",
            Self::CrawlerBiteRight => "CrawlerBiteRIGHT",
            Self::EndDeath => "EndDeath",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerHitReactionContactKind {
    PushAwayZombie,
    Defend,
}
/// Captures the actual attackedBy actor identity at the animation event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerHitReactionContact {
    pub attacker: usize,
    pub kind: PlayerHitReactionContactKind,
}
#[derive(Clone, Copy, Debug)]
struct HitReactionRequest {
    attacker: usize,
    reaction: PlayerHitReaction,
    from_behind: bool,
}
struct AnimState {
    hit_reaction: Option<HitReactionRequest>,
    /// `hitpvp`, `hitReaction` ShotChest: a blast hit the player
    blast_reaction: bool,
    /// PlayerHitReactionPVPState is running, as a sub-state or as the root
    blast_active: bool,
    hit_reaction_contacts: Vec<PlayerHitReactionContact>,
    stomp_request: Option<usize>,
    stomp: Option<StompAttack>,
    stomp_contacts: Vec<usize>,
    melee_request: Option<MeleeRequest>,
    melee_attack: Option<MeleeAttack>,
    melee_contacts: Vec<MeleeContact>,
    firearm_request: Option<FirearmRequest>,
    firearm_aim_angle: f32,
    firearm_mode: &'static str,
    firearm_attack: Option<FirearmAttack>,
    firearm_contacts: Vec<FirearmContact>,
    firearm_action: Option<FirearmAction>,
    firearm_action_contacts: Vec<FirearmActionContact>,
    shove: Option<ShoveAttack>,
    shove_candidate: Option<ShoveInitiationFacts>,
    shove_contacts: Vec<bool>,
    melee_delay: f32,
    equipment_weapon: &'static str,
    ranged_weapon: bool,
    equipment_gloves: WallClimbGloves,
    inventory_action: Option<(&'static str, &'static str)>,
    /// The variables of FitnessState, and the animation events it had
    exercise: super::exercise::ExerciseVariables,
    exercise_events: Vec<(String, String)>,
    /// Slots written by animation events that have no field of their own (KnifeCritStarted,
    /// hideEquippedHandL...), by lower-case name
    variables: std::collections::BTreeMap<String, SlotValue>,
    /// the zombies at the window the player climbs through
    climb_zombies: Vec<ClimbZombie>,
    /// the models a timed action puts in the hands
    hand_models: super::exercise::HandModels,
    /// the models of the items attached to the body
    attached_models: Vec<super::exercise::AttachedModel>,
    /// the variables the session's Lua and timed actions set (`ExerciseRequest::others`)
    session_variables: std::collections::BTreeMap<String, SlotValue>,
    /// what the states below changed of them, for the session (`ExerciseNews::others`)
    shared_news: Vec<(String, Option<SlotValue>)>,
    /// PlayerSitOnGroundState called `StopAllActionQueue`
    stop_actions: bool,
    /// IsoGameCharacter.sitOnGround
    sit_on_ground: bool,
    /// The furniture to sit on, and IsoGameCharacter.isSittingOnFurniture
    seat: Option<super::exercise::Seat>,
    sit_on_furniture: bool,
    /// The seat the player has just left (PlayerGetUpState.ejectFromSolidFurniture)
    left_seat: Option<super::exercise::Seat>,
    /// PlayerEmoteState is on as a sub-state
    emote: bool,
    /// PlayerExtState is on as a sub-state, and how many times it was (its sounds are once each)
    ext: bool,
    ext_serial: u32,
    /// IsoPlayer.extUpdateCount
    ext_update_count: f32,
    /// The layer of the `PlaySoundNoBlend` being handled blends
    layer_blending: bool,
    ai: AiState,
    state_run: bool,
    state_sprint: bool,
    state_aim: bool,
    state_aim_floor: bool,
    state_aim_floor_distance: f32,
    state_strafe_aim: bool,
    state_strafe_speed: f32,
    momentum: f32,
    max_twist: f32,
    target_twist: f32,
    excess_twist: f32,
    turning: bool,
    turning90: bool,
    turning_around: bool,
    initial_turning_around_target: f32,
    previous_state: String,
    indoors: bool,
    footsteps: Vec<PlayerFootstep>,
    sound_cues: super::player_sound_cues::SoundCues,
    height_above_floor: f32,
    /// the variable TripObstacleType is "tree"
    trip_tree: bool,
    /// attacks started (`SoundCues::enter`)
    attack_serial: u32,
    fence: Option<LowFenceClimb>,
    wall_climb: Option<WallClimb>,
    wall_ready_to_run: bool,
    rope: Option<RopeClimb>,
    rope_exit: Option<(Square, Square)>,
    rope_time: f32,
    rope_penalty: f32,
    skeleton_flips: Vec<(u32, String)>,
    window: Option<WindowAction>,
    window_mutation: Option<(Square, Square, WindowMutation)>,
    /// the blows of SmashWindowState that landed on a car's window
    car_blows: u32,
    floor_glass_pickup: Option<(Square, Square)>,
    requires_slow_idle_blend: Option<bool>,
    bump_side: Option<BumpSide>,
    /// IsoGameCharacter.bumpFallType
    bump_fall_type: &'static str,
    /// IsoGameCharacter.lungeFallTimer
    lunge_fall_timer: f32,
    /// the session's first timed action is to be stopped (`ExerciseNews::force_stop`)
    force_stop_action: bool,
    bump_done: bool,
    bump_fall: bool,
    bump_staggered: bool,
    bump_fall_finished: Option<bool>,
    bumped_character: Option<u64>,
    bump_count: i32,
    fall_on_front: bool,
    collision_voice: Option<bool>,
    collide_wall: bool,
    wall_contact: WallContact,
    last_collide_time: f32,
    get_up_walk: Option<bool>,
    get_up_quick: Option<bool>,
    fall_damage: FallDamage,
    last_landing: Option<(FallDamage, LandingImpact)>,
    land_anim_finished: Option<bool>,
    get_up_from_fall: Option<bool>,
    knocked_down: bool,
    was_knocked_down: bool,
    reanimate_timer: f32,
    death_from_fall: bool,
    death_drag_down: bool,
    playing_death_sound: bool,
    ground_anim_end: Option<bool>,
    grapple: super::grapple::Grapple,
    /// PlayerDraggingCorpse's GRUNT_COUNTER and IsoPlayer.GrapplerGruntChance
    grunt_counter: i32,
    grunt_chance: i32,
}

impl Default for AnimState {
    fn default() -> Self {
        Self {
            hit_reaction: None,
            blast_reaction: false,
            blast_active: false,
            hit_reaction_contacts: Vec::new(),
            stomp_request: None,
            stomp: None,
            stomp_contacts: Vec::new(),
            shove: None,
            shove_candidate: None,
            shove_contacts: Vec::new(),
            melee_delay: 0.0,
            melee_request: None,
            melee_attack: None,
            melee_contacts: Vec::new(),
            firearm_request: None,
            firearm_aim_angle: 0.0,
            firearm_mode: "",
            firearm_attack: None,
            firearm_contacts: Vec::new(),
            firearm_action: None,
            firearm_action_contacts: Vec::new(),
            equipment_weapon: "",
            ranged_weapon: false,
            equipment_gloves: WallClimbGloves::None,
            inventory_action: None,
            exercise: Default::default(),
            exercise_events: Vec::new(),
            variables: Default::default(),
            climb_zombies: Vec::new(),
            hand_models: None,
            attached_models: Vec::new(),
            session_variables: Default::default(),
            shared_news: Vec::new(),
            stop_actions: false,
            sit_on_ground: false,
            seat: None,
            sit_on_furniture: false,
            left_seat: None,
            emote: false,
            ext: false,
            ext_serial: 0,
            ext_update_count: 0.0,
            layer_blending: false,
            ai: AiState::Idle,
            state_run: false,
            state_sprint: false,
            state_aim: false,
            state_aim_floor: false,
            state_aim_floor_distance: 0.0,
            state_strafe_aim: false,
            state_strafe_speed: 1.0,
            momentum: 0.0,
            max_twist: 15.0,
            target_twist: 0.0,
            excess_twist: 0.0,
            turning: false,
            turning90: false,
            turning_around: false,
            initial_turning_around_target: 0.0,
            previous_state: String::new(),
            indoors: false,
            footsteps: Vec::new(),
            sound_cues: Default::default(),
            height_above_floor: 0.0,
            trip_tree: false,
            attack_serial: 0,
            fence: None,
            wall_climb: None,
            wall_ready_to_run: false,
            rope: None,
            rope_exit: None,
            rope_time: 0.0,
            rope_penalty: 0.0,
            skeleton_flips: Vec::new(),
            window: None,
            window_mutation: None,
            car_blows: 0,
            floor_glass_pickup: None,
            requires_slow_idle_blend: None,
            bump_side: None,
            bump_fall_type: "",
            lunge_fall_timer: 0.0,
            force_stop_action: false,
            bump_done: false,
            bump_fall: false,
            bump_staggered: false,
            bump_fall_finished: None,
            bumped_character: None,
            bump_count: 0,
            fall_on_front: false,
            collision_voice: None,
            collide_wall: false,
            wall_contact: WallContact::default(),
            last_collide_time: 0.0,
            get_up_walk: None,
            get_up_quick: None,
            fall_damage: FallDamage::default(),
            last_landing: None,
            land_anim_finished: None,
            get_up_from_fall: None,
            knocked_down: false,
            was_knocked_down: false,
            reanimate_timer: 0.0,
            death_from_fall: false,
            death_drag_down: false,
            playing_death_sound: false,
            ground_anim_end: None,
            grapple: super::grapple::Grapple::default(),
            grunt_counter: 0,
            grunt_chance: 0,
        }
    }
}

impl AnimState {
    /// IsoPlayer.isPerformingAnAction as the session's timed action set it.
    fn session_action(&self) -> bool {
        self.session_variables.get("isperforminganaction") == Some(&SlotValue::Bool(true))
    }
    /// setVariable and clearVariable of a variable the session's Lua reads and writes too (`name` in lower case).
    fn set_shared(&mut self, name: &str, value: Option<SlotValue>) {
        if self.session_variables.get(name) == value.as_ref() {
            return;
        }
        match &value {
            Some(v) => self.session_variables.insert(name.to_string(), v.clone()),
            None => self.session_variables.remove(name),
        };
        self.shared_news.push((name.to_string(), value));
    }
    /// IsoGameCharacter.setSitOnGround
    fn set_sit_on_ground(&mut self, sitting: bool) {
        self.sit_on_ground = sitting;
        self.set_shared("sitonground", sitting.then_some(SlotValue::Bool(true)));
    }
    /// IsoGameCharacter.setSittingOnFurniture
    fn set_sit_on_furniture(&mut self, sitting: bool) {
        self.sit_on_furniture = sitting;
        self.set_shared(
            "sittingonfurniture",
            sitting.then_some(SlotValue::Bool(true)),
        );
    }
    /// PlayerSitOnFurnitureState.exit, the variables; also of its abortSitting
    fn clear_sitting_variables(&mut self) {
        for name in ["forcegetup", "sitonfurnitureanim", "sitonfurniturestarted"] {
            self.set_shared(name, None);
        }
    }
    /// PlayerSitOnFurnitureState.execute. The furniture that is gone is the session's (lua::sit_furniture), the zombie
    /// next to the player the caller's (`get_up_quick`).
    fn sit_furniture(&mut self, pressed_movement: bool) {
        if pressed_movement {
            self.stop_actions = true;
            self.set_shared("forcegetup", Some(SlotValue::Bool(true)));
        } else if self.session_variables.get("sitonfurniturestarted")
            == Some(&SlotValue::Bool(true))
        {
            self.set_shared(
                "sitonfurnitureanim",
                Some(SlotValue::String(Some("Idle".into()))),
            );
        }
    }
    /// PlayerSitOnGroundState.execute. NOT PORTED: a fire near the player (`checkFire`), so nobody warms their hands
    /// and no draw is made.
    fn sit_on_ground(&mut self, pressed_movement: bool) {
        if pressed_movement {
            self.stop_actions = true;
            self.set_shared("forcegetup", Some(SlotValue::Bool(true)));
        }
        if self.session_variables.get("sitgroundstarted") == Some(&SlotValue::Bool(true)) {
            self.set_shared("firenear", None);
            self.set_shared(
                "sitgroundanim",
                Some(SlotValue::String(Some("Idle".into()))),
            );
        }
    }
    /// IsoGameCharacter.updateMovementMomentum:9304; uses isPlayerMoving, not root displacement.
    fn update_momentum(&mut self, player: &LocalPlayer, dt: f32) {
        if player.player_moving && !player.aiming {
            let time = self.momentum * 0.55;
            self.momentum = if time >= 0.55 {
                1.0
            } else {
                ((time + dt) / 0.55).clamp(0.0, 1.0)
            };
        } else {
            let time = (1.0 - self.momentum) * 0.25;
            self.momentum = if time >= 0.25 {
                0.0
            } else {
                1.0 - ((time + dt) / 0.25).clamp(0.0, 1.0)
            };
        }
    }

    /// IdleState.setParams/enter and PlayerMovementState/PlayerAimState/
    /// PlayerStrafeState.setParams on enter/exit. Java maps
    /// movement, run, sprint to the same singleton AI state, so a gait change alone does
    /// not re-enter it. aim-strafe is the same singleton as strafe, so
    /// StateMachine.ensureSubstateActive skips that AI substate while the
    /// animation layer still plays it. These states' execute/animEvent/
    /// getDeltaModifiers are base no-ops in the local no-combat slice.
    fn change_ai(&mut self, player: &mut LocalPlayer, ai: AiState) {
        if self.ai == ai {
            return;
        }
        let music = match ai {
            AiState::ClimbFence => Some("HopFence"),
            AiState::ClimbWall => Some("ClimbWall"),
            AiState::ClimbWindow => Some("ClimbThroughWindow"),
            _ => None,
        };
        if let Some(event) = music {
            self.sound_cues
                .push(super::player_sound_cues::SoundCue::Music(event));
        }
        self.snapshot_ai_params(player, self.ai);
        if self.ai.is_rope() {
            if let Some(mut rope) = self.rope.take() {
                rope.exit(player);
            }
            self.rope_exit = None;
            self.rope_time = 0.0;
        }
        if self.ai == AiState::ClimbFence {
            if self.fence.is_some_and(|f| f.vault_fall) {
                player.sprinting = false;
            }
            self.fence = None;
            if !ai.is_rope() {
                self.rope = None;
                self.rope_exit = None;
            }
            player.ignore_movement = false;
        }
        if self.ai == AiState::ClimbWall {
            if let Some(wall) = self.wall_climb.take() {
                wall.exit(player);
            }
            self.wall_ready_to_run = false;
        }
        if self.ai.is_window() {
            // ClimbThroughWindowState.exit: setHitReaction("") after a fall
            if self
                .window
                .is_some_and(|w| matches!(w.climb_failed, Some("fallback" | "fallfront")))
            {
                self.hit_reaction = None;
            }
            self.window = None;
            if !ai.is_rope() {
                self.rope = None;
                self.rope_exit = None;
            }
            player.ignore_movement = false;
        }
        if self.ai == AiState::Bumped {
            self.bump_side = None;
            self.bump_fall_type = "";
            self.bump_staggered = false;
            self.bump_fall = false;
            self.bump_fall_finished = None;
            self.bumped_character = None;
            self.collision_voice = None;
            player.on_floor = false;
            player.block_movement = false;
        }
        if self.ai == AiState::CollideWall {
            self.collide_wall = false;
            self.collision_voice = None;
            player.ignore_movement = false;
        }
        if self.ai == AiState::Falling {
            self.land_anim_finished = None;
            self.fall_damage.reset();
        }
        if self.ai == AiState::FallDown {
            // PlayerFallDownState.exit.
            player.ignore_movement = false;
            player.on_floor = true;
        }
        if self.ai == AiState::KnockedDown {
            player.ignore_movement = false;
            player.block_movement = false;
            self.knocked_down = false;
            player.on_floor = true;
            self.was_knocked_down = true;
        }
        if self.ai == AiState::OnGround {
            player.ignore_movement = false;
            player.block_movement = false;
        }
        if self.ai == AiState::GetUp {
            self.get_up_walk = None;
            self.was_knocked_down = false;
            self.fall_on_front = false;
            player.on_floor = false;
            player.ignore_movement = false;
            player.block_movement = false;
        }
        if self.ai == AiState::Shove {
            // SwipeStatePlayer.exit: clear attack and movement flags.
            self.shove = None;
            player.sprinting = false;
            player.force_sprint = false;
            player.ignore_movement = false;
            player.block_movement = false;
        }
        if self.ai == AiState::Stomp {
            self.stomp = None;
        }
        if self.ai == AiState::HitReaction {
            // PlayerHitReactionState.exit. All four graph roots are the same
            // Java State singleton; change_ai returns early between them.
            player.ignore_movement = false;
            self.hit_reaction = None;
        }
        if self.ai == AiState::Fitness {
            // FitnessState.exit
            player.ignore_movement = false;
            let v = &mut self.exercise;
            for name in [
                "FitnessFinished",
                "ExerciseStarted",
                "ExerciseHand",
                "FitnessStruggle",
            ] {
                v.set(name, None);
            }
            v.set("ExerciseEnded", Some(SlotValue::Bool(true)));
        }
        if self.ai == AiState::ForceOpen {
            player.ignore_movement = false;
        }
        if self.ai == AiState::GetUp {
            // PlayerGetUpState.exit
            self.set_sit_on_ground(false);
            if self.sit_on_furniture {
                self.left_seat = self.seat.take();
                self.set_sit_on_furniture(false);
            }
        }
        if self.ai == AiState::SitOnGround && self.hit_reaction.is_none() {
            // PlayerSitOnGroundState.exit
            self.set_shared("sitgroundstarted", None);
            self.set_shared("forcegetup", None);
            self.set_shared("sitgroundanim", None);
            player.ignore_movement = false;
        }
        if self.ai == AiState::SitOnFurniture {
            // PlayerSitOnFurnitureState.exit; a hit's abortSitting
            self.clear_sitting_variables();
            player.ignore_movement = false;
            if self.hit_reaction.is_some() {
                self.seat = None;
                self.set_sit_on_furniture(false);
            }
        }
        if self.ai == AiState::Fishing {
            // FishingState.exit
            self.set_shared("forcegetup", None);
            self.set_shared("fishingfinished", Some(SlotValue::Bool(true)));
            self.set_shared("fishingstage", None);
        }
        if matches!(self.ai, AiState::PickUpBody | AiState::DraggingCorpse) {
            // SwipeStatePlayer.exit and PlayerDraggingCorpse.exit
            player.sprinting = false;
            player.force_sprint = false;
            player.ignore_movement = false;
            player.block_movement = false;
            self.grapple.grab_anim = false;
            let off = SlotValue::Bool(false);
            self.variables.insert("aimflooranim".into(), off);
            if self.ai == AiState::PickUpBody {
                self.grapple.do_grapple = false;
            } else if self.grapple.grappling && self.grapple.result.is_empty() {
                self.grapple.let_go_of_grappled("Dropped");
            }
        }
        if matches!(ai, AiState::PickUpBody | AiState::DraggingCorpse) {
            // SwipeStatePlayer.enter and PlayerDraggingCorpse.enter. NOT PORTED: the attack variables SwipeStatePlayer
            // works out for the frame of `pickUpBody`, which strikes nothing
            self.grapple.grab_anim = false;
            self.stop_actions = true;
            self.grunt_counter = 0;
            let speed = if self.grapple.other.skeleton {
                1.2
            } else {
                0.8
            };
            let speed = SlotValue::Float(speed);
            self.variables.insert("walkspeedgrapple".into(), speed);
        }
        let previous = self.ai;
        self.ai = ai;
        if ai == AiState::Idle {
            player.aiming = false;
            if !self.death_from_fall {
                player.on_floor = false;
            }
        } else if ai.ignores_movement() {
            // Enter only via a validated request. All unsupported outcome
            // branches are excluded at initiation, not rolled and overridden.
            player.ignore_movement = true;
            if matches!(ai, AiState::ClimbFence | AiState::ClimbWindow) {
                player.dirty_recalc_grid_stack_time = 20.0;
            }
            if let Some(w) = self.window {
                // Valid cardinal direction already checked by request.
                let _ = player.base.set_forward_iso_direction(w.span.dir);
            }
        } else {
            self.snapshot_ai_params(player, ai);
        }
        match ai {
            AiState::HitReaction => {
                // PlayerHitReactionState.enter: forceStop first action,
                // ignoreMovement=true, setIsAiming(false). The desktop owns
                // Lua action rollback; clear the controller's action binding.
                player.aiming = false;
                self.inventory_action = None;
                player.timed_action_active = false;
                self.melee_attack = None;
                self.melee_request = None;
                self.firearm_request = None;
                self.firearm_attack = None;
                self.firearm_action = None;
                self.shove = None;
                self.shove_candidate = None;
                self.stomp = None;
                self.stomp_request = None;
            }
            AiState::SitOnGround => {
                // PlayerSitOnGroundState.enter
                self.set_sit_on_ground(true);
                if previous == AiState::Idle {
                    self.set_shared("sitgroundstarted", None);
                    self.set_shared("forcegetup", None);
                    self.set_shared("sitgroundanim", None);
                }
            }
            AiState::SitOnFurniture => {
                // PlayerSitOnFurnitureState.enter
                self.set_sit_on_furniture(true);
                self.set_shared("forcegetup", None);
                if previous == AiState::Idle {
                    self.set_shared("sitonfurnitureanim", None);
                    self.set_shared("sitonfurniturestarted", None);
                }
            }
            AiState::Fishing => {
                // FishingState.enter
                self.set_shared("fishingfinished", Some(SlotValue::Bool(false)));
            }
            AiState::Fitness => {
                // FitnessState.enter (ignoreMovement above)
                let v = &mut self.exercise;
                v.set("FitnessFinished", Some(SlotValue::Bool(false)));
                v.set("ExerciseStarted", None);
                v.set("ExerciseEnded", None);
            }
            AiState::Stomp => {
                if let Some(a) = self.stomp.as_mut() {
                    a.entered = true;
                    a.initiate = false;
                }
            }
            AiState::Shove => {
                // SwipeStatePlayer.enter consumes initiateAttack.
                if let Some(attack) = self.shove.as_mut() {
                    attack.initiate = false;
                    attack.entered = true;
                }
            }
            AiState::Bumped => {
                self.bump_done = false;
                self.bump_fall_finished = Some(false);
                player.block_movement = true;
            }
            AiState::CollideWall => {
                player.aiming = false;
                self.collide_wall = true;
            }
            AiState::Falling => {
                // PlayerFallingState does not set ignoreMovement.
                self.land_anim_finished = None;
            }
            AiState::FallDown => {
                // PlayerFallDownState.enter: clear knockedDown; Kill(null) in local SP.
                self.knocked_down = false;
                if player.is_dead() {
                    player.base.health = 0.0;
                    player.body_damage.overall_body_health = 0.0;
                }
            }
            AiState::KnockedDown => {
                player.block_movement = true;
            }
            AiState::OnGround => {
                player.block_movement = true;
                self.ground_anim_end = Some(false);
            }
            AiState::GetUp => {
                player.block_movement = true;
                player.force_run = false;
                player.force_sprint = false;
                self.get_up_quick = Some(
                    player.pressed_run_button.unwrap_or(false)
                        || player.moodles.get_moodle_level(MoodleType::Panic) > 1,
                );
                if player.pressed_movement.unwrap_or(false) {
                    self.get_up_walk = Some(true);
                }
            }
            _ => {}
        }
    }

    fn snapshot_ai_params(&mut self, player: &LocalPlayer, ai: AiState) {
        match ai {
            AiState::Idle
            | AiState::ClimbFence
            | AiState::ClimbWall
            | AiState::ClimbRope
            | AiState::ClimbDownRope
            | AiState::OpenWindow
            | AiState::CloseWindow
            | AiState::ClimbWindow
            | AiState::SmashWindow
            | AiState::Shove
            | AiState::Stomp
            | AiState::WindowAux
            | AiState::SlowIdleBlend
            | AiState::Bumped
            | AiState::CollideWall
            | AiState::GetUp
            | AiState::Falling
            | AiState::FallDown
            | AiState::KnockedDown
            | AiState::OnGround
            | AiState::Fitness
            | AiState::SitOnGround
            | AiState::SitOnFurniture
            | AiState::Fishing
            | AiState::ForceOpen
            | AiState::PickUpBody
            | AiState::DraggingCorpse
            | AiState::Swipe
            | AiState::HitReaction
            | AiState::HitReactionPvp => {}
            AiState::Movement => {
                self.state_run = player.is_running();
                self.state_sprint = player.is_sprinting();
            }
            AiState::Aim => {
                self.state_aim = player.aiming;
                self.state_aim_floor = false;
                self.state_aim_floor_distance = 0.0;
            }
            AiState::Strafe => {
                self.state_strafe_aim = player.aiming;
                self.state_strafe_speed = if player.strafe_speed_set {
                    player.strafe_speed
                } else {
                    1.0
                };
            }
        }
    }

    /// IsoGameCharacter.shouldBeTurning/90/Around:10919-10963.
    /// PlayerMovementState doesn't override isMoving; it uses the default false.
    fn update_turning(
        &mut self,
        player: &LocalPlayer,
        animation: &AnimationPlayer,
        ctx: &mut ActionContext,
    ) {
        let degrees = 180.0f32 / std::f32::consts::PI;
        self.target_twist = degrees * animation.target_twist_angle;
        self.excess_twist = degrees * animation.excess_twist;
        let twisting = self.target_twist.abs() > 1.0;
        self.turning = if player.player_moving {
            twisting
        }
        // IsoPlayer.isAttacking: ordinary non-NONE AttackType.
        // IsoGameCharacter.shouldBeTurning permits turning while
        // attacking, even without an excess twist. Floor attacks
        // are intentionally excluded.
        else if self.melee_attack.is_some() {
            true
        } else {
            self.excess_twist.abs() > 1.0 || (self.turning && twisting)
        };
        self.turning90 = self.turning && (self.turning90 || self.target_twist.abs() > 65.0);
        let was_turning_around = self.turning_around;
        self.turning_around =
            self.turning && self.target_twist.abs() > if was_turning_around { 45.0 } else { 110.0 };
        // IsoGameCharacter.setTurningAround emits global events before action-context evaluation.
        let direction = pz_math::rad_to_deg(animation.target_angle);
        if self.turning_around && !was_turning_around {
            ctx.report_event("Turn180Started");
            self.initial_turning_around_target = direction;
        } else if self.turning_around && was_turning_around {
            let diff = pz_math::rad_to_deg(pz_math::get_closest_angle(
                pz_math::deg_to_rad(self.initial_turning_around_target),
                pz_math::deg_to_rad(direction),
            ));
            if diff.abs() > 90.0 {
                ctx.report_event("Turn180TargetChanged");
                self.turning_around = false;
            }
        }
    }

    fn get_variable(&self, player: &LocalPlayer, key: &str) -> Option<AnimationVariableSlot> {
        let (value, read_only) = match key.trim().to_ascii_lowercase().as_str() {
            "isturning" => (SlotValue::Bool(self.turning), false),
            "isturning90" => (SlotValue::Bool(self.turning90), false),
            "isturningaround" => (SlotValue::Bool(self.turning_around), false),
            "targettwist" => (SlotValue::Float(self.target_twist), true),
            "excesstwist" => (SlotValue::Float(self.excess_twist), true),
            "maxtwist" => (SlotValue::Float(self.max_twist), false),
            "momentumscalar" => (SlotValue::Float(self.momentum), false),
            "previousstate" => (SlotValue::String(Some(self.previous_state.clone())), true),
            "bonfloor" => (SlotValue::Bool(player.on_floor), false),
            "canclimbdownrope" => (
                SlotValue::Bool(
                    (self
                        .fence
                        .is_some_and(|f| f.to_rope && player.current_square == Some(f.end))
                        || self.window.is_some_and(|w| {
                            w.span.to_rope && player.current_square == Some(w.span.end)
                        }))
                        && self.rope.is_some(),
                ),
                true,
            ),
            "climbrope" => (
                SlotValue::Bool(self.ai.is_rope() && self.rope.is_some_and(|r| r.climb_rope)),
                false,
            ),
            "blandlight" => (SlotValue::Bool(self.fall_damage.damaging), true),
            "blandlightmask" => (
                SlotValue::Bool(
                    self.fall_damage.damaging && self.fall_damage.severity == FallSeverity::Light,
                ),
                true,
            ),
            "bhardfall" => (
                SlotValue::Bool(self.fall_damage.severity == FallSeverity::Hard),
                true,
            ),
            "bhardfall2" => (SlotValue::Bool(self.fall_damage.is_more_than_hard()), true),
            "fallimpactseverity" => (
                SlotValue::String(Some(format!("{:?}", self.fall_damage.severity))),
                true,
            ),
            "blandanimfinished" => (SlotValue::Bool(self.land_anim_finished?), false),
            "bgetupfromfall" => (SlotValue::Bool(self.get_up_from_fall?), false),
            "bgetupfromknees" | "bgetupfromprone" => (SlotValue::Bool(false), false),
            "bknockeddown" => (SlotValue::Bool(self.knocked_down), false),
            "banimend" => (SlotValue::Bool(self.ground_anim_end?), false),
            "bundervehicle" => (SlotValue::Bool(false), true),
            "fallonfront" => (SlotValue::Bool(self.fall_on_front), false),
            "bumped" => (SlotValue::Bool(self.bump_side.is_some()), true),
            "bumptype" => (
                SlotValue::String(Some(self.bump_side.map_or("", BumpSide::as_str).into())),
                false,
            ),
            "bumpdone" => (SlotValue::Bool(self.bump_done), false),
            "bumpfall" => (SlotValue::Bool(self.bump_fall), false),
            "bumpfalltype" => (SlotValue::String(Some(self.bump_fall_type.into())), false),
            "bumpstaggered" => (SlotValue::Bool(self.bump_staggered), false),
            "bumpfallanimfinished" => (SlotValue::Bool(self.bump_fall_finished?), false),
            "collidetype" => (
                SlotValue::String(self.collide_wall.then(|| "wall".into())),
                false,
            ),
            "playervoicesound" if self.ai.is_collision_reaction() => {
                (SlotValue::Bool(self.collision_voice?), false)
            }
            "getupwalk" => (SlotValue::Bool(self.get_up_walk?), false),
            "getupquick" => (SlotValue::Bool(self.get_up_quick?), false),
            "bclient" => (SlotValue::Bool(false), true),
            "onbed" => (SlotValue::Bool(false), true),
            "sittingonfurniture" => (SlotValue::Bool(self.sit_on_furniture), true),
            "sitonground" => (SlotValue::Bool(self.sit_on_ground), true),
            "climbfencestarted" if self.ai == AiState::ClimbWall => {
                (SlotValue::Bool(self.wall_climb.as_ref()?.started), false)
            }
            "climbfencefinished" if self.ai == AiState::ClimbWall => {
                (SlotValue::Bool(self.wall_climb.as_ref()?.finished), false)
            }
            "climbfenceoutcome" if self.ai == AiState::ClimbWall => (
                SlotValue::String(Some(
                    if self.wall_climb.as_ref()?.success {
                        "success"
                    } else {
                        "fail"
                    }
                    .into(),
                )),
                false,
            ),
            "climbfencestruggle" if self.ai == AiState::ClimbWall => {
                (SlotValue::Bool(self.wall_climb.as_ref()?.struggle), false)
            }
            "climbfencereadytorun" if self.ai == AiState::ClimbWall => {
                (SlotValue::Bool(self.wall_ready_to_run), false)
            }
            "playervoicesound" if self.ai == AiState::ClimbWall => (
                SlotValue::Bool(self.wall_climb.as_ref()?.voice_played),
                false,
            ),
            "climbingfence" if self.ai == AiState::ClimbFence => (SlotValue::Bool(true), false),
            "climbfencestarted" if self.ai == AiState::ClimbFence => {
                (SlotValue::Bool(self.fence?.started), false)
            }
            "climbfencefinished" if self.ai == AiState::ClimbFence => {
                (SlotValue::Bool(self.fence?.finished), false)
            }
            "climbfenceoutcome" if self.ai == AiState::ClimbFence => (
                SlotValue::String(Some(
                    if self.fence?.to_rope {
                        "rope"
                    } else if self.fence?.vault_fall {
                        "fall"
                    } else {
                        "success"
                    }
                    .into(),
                )),
                false,
            ),
            "vaultoverrun" if self.ai == AiState::ClimbFence => {
                (SlotValue::Bool(self.fence?.vault_run), false)
            }
            "vaultoversprint" if self.ai == AiState::ClimbFence => (
                SlotValue::Bool(self.fence?.vault_sprint && !self.fence?.vault_run),
                false,
            ),
            "fencelungex" | "fencelungey" if self.ai == AiState::ClimbFence => {
                (SlotValue::Float(0.0), false)
            }
            "playervoicesound" if self.ai == AiState::ClimbFence => {
                (SlotValue::Bool(self.fence?.voice_played), false)
            }
            "bopenwindow" if self.ai == AiState::OpenWindow => {
                (SlotValue::Bool(self.window?.operating), false)
            }
            "bclosewindow" if self.ai == AiState::CloseWindow => {
                (SlotValue::Bool(self.window?.operating), false)
            }
            "bsmashwindow" if self.ai == AiState::SmashWindow => {
                (SlotValue::Bool(self.window?.operating), false)
            }
            "ownersmashedit" if self.ai == AiState::SmashWindow => {
                (SlotValue::Bool(self.window?.smashed_it), false)
            }
            "openwindowoutcome" if self.ai == AiState::OpenWindow => (
                SlotValue::String(Some(self.window?.outcome_name()?.into())),
                false,
            ),
            "closewindowoutcome" if self.ai == AiState::CloseWindow => (
                SlotValue::String(Some(self.window?.outcome_name()?.into())),
                false,
            ),
            "stopafteranimlooped" if self.ai.is_window() => (
                SlotValue::String(Some(self.window?.stop_after?.into())),
                false,
            ),
            "climbwindowstarted" if self.ai == AiState::ClimbWindow => {
                (SlotValue::Bool(self.window?.span.started), false)
            }
            "climbwindowend" if self.ai == AiState::ClimbWindow => {
                (SlotValue::Bool(self.window?.climb_end), false)
            }
            "climbwindowfinished" if self.ai == AiState::ClimbWindow => {
                (SlotValue::Bool(self.window?.span.finished), false)
            }
            "climbwindowoutcome" if self.ai == AiState::ClimbWindow => (
                SlotValue::String(Some(self.window?.climb_outcome().into())),
                false,
            ),
            "playervoicesound" if self.ai == AiState::ClimbWindow => {
                (SlotValue::Bool(self.window?.span.voice_played), false)
            }
            "isperforminganaction" => (
                SlotValue::Bool(
                    self.firearm_action.is_some_and(|a| !a.finishing)
                        || self.inventory_action.is_some()
                        || self.session_action()
                        || self
                            .window
                            .is_some_and(|w| w.aux.is_some() && w.action_started),
                ),
                true,
            ),
            "performingaction" if self.firearm_action.is_some() => (
                SlotValue::String(Some(
                    match self.firearm_action?.request.kind {
                        FirearmActionKind::LoadBullets => "InsertBullets",
                        FirearmActionKind::UnloadBullets => "RemoveBullets",
                        _ => "Reload",
                    }
                    .into(),
                )),
                false,
            ),
            "updateloadbulletstime" if self.firearm_action.is_some_and(|a| a.magazine()) => {
                (SlotValue::Float(self.firearm_action?.load_time), false)
            }
            "weaponreloadtype" if self.firearm_action.is_some() => (
                SlotValue::String(Some(self.firearm_action?.request.reload_type.into())),
                false,
            ),
            "reloadspeed" if self.firearm_action.is_some() => (
                SlotValue::Float(self.firearm_action?.request.reload_speed),
                false,
            ),
            "isloading" if self.firearm_action.is_some() => (
                SlotValue::Bool(
                    self.firearm_action
                        .is_some_and(|a| a.request.kind == FirearmActionKind::InsertMagazine),
                ),
                false,
            ),
            "isunloading" if self.firearm_action.is_some() => (
                SlotValue::Bool(
                    self.firearm_action
                        .is_some_and(|a| a.request.kind == FirearmActionKind::EjectMagazine),
                ),
                false,
            ),
            "isracking" if self.firearm_action.is_some() => (
                SlotValue::Bool(
                    self.firearm_action
                        .is_some_and(|a| a.request.kind == FirearmActionKind::Rack),
                ),
                false,
            ),
            "performingaction" if self.window.is_some_and(|w| w.action_started) => (
                SlotValue::String(Some(self.window?.aux?.animation().into())),
                false,
            ),
            "performingaction" if self.inventory_action.is_some() => (
                SlotValue::String(Some(self.inventory_action?.0.into())),
                false,
            ),
            "wearclothinglocation" if self.inventory_action.is_some() => (
                SlotValue::String(Some(self.inventory_action?.1.into())),
                false,
            ),
            "lootposition" if self.window.is_some_and(|w| w.action_started) => {
                let position = match self.window?.aux? {
                    AdjacentAction::Window(WindowAuxAction::RemoveGlass) => "Mid",
                    AdjacentAction::Window(WindowAuxAction::AddSheet) => "High",
                    AdjacentAction::PickupFloorGlass => "Low",
                    _ => return None,
                };
                (SlotValue::String(Some(position.into())), false)
            }
            "removebarricade" if self.window.is_some_and(|w| w.action_started) => {
                let position = match self.window?.aux? {
                    AdjacentAction::Window(WindowAuxAction::Unbarricade {
                        crowbar: true,
                        high: true,
                    }) => "CrowbarHigh",
                    AdjacentAction::Window(WindowAuxAction::Unbarricade {
                        crowbar: true,
                        high: false,
                    }) => "CrowbarMid",
                    _ => return None,
                };
                (SlotValue::String(Some(position.into())), false)
            }
            "requiresslowidleblend" => (SlotValue::Bool(self.requires_slow_idle_blend?), false),
            // These registered callbacks are false in the checked naked, standing, no-combat,
            // no-trees/no-timed-action slice. Unregistered variables remain absent, not false slots.
            "bdoshove" => (
                SlotValue::Bool(self.shove.is_some() || self.stomp.is_some()),
                true,
            ),
            "bdostomp" => (SlotValue::Bool(self.stomp.is_some()), true),
            "isstompanim" => (SlotValue::Bool(self.stomp.is_some_and(|a| a.anim)), true),
            "initiateattack" => (
                SlotValue::Bool(
                    self.shove.is_some_and(|a| a.initiate)
                        || self.melee_attack.is_some_and(|a| a.initiate)
                        || self.stomp.is_some_and(|a| a.initiate)
                        || self.firearm_attack.is_some_and(|a| a.initiate),
                ),
                true,
            ),
            "attackanim" => (
                SlotValue::Bool(
                    self.melee_attack.is_some_and(|a| a.anim)
                        || self.firearm_attack.is_some_and(|a| a.anim),
                ),
                true,
            ),
            "criticalhit" => (
                SlotValue::Bool(self.melee_attack.is_some_and(|a| a.critical)),
                true,
            ),
            "aimflooranim" => (
                SlotValue::Bool(
                    self.stomp.is_some()
                        || self
                            .melee_attack
                            .as_ref()
                            .is_some_and(|a| a.request.floor_target.is_some()),
                ),
                true,
            ),
            "attacktype" => (
                SlotValue::String(Some(self.melee_attack.map_or("", |a| a.attack_type).into())),
                true,
            ),
            "attackvariationx" => (
                SlotValue::Float(self.melee_attack.map_or(0.0, |a| a.variation)),
                true,
            ),
            "attackvariationy" => (SlotValue::Float(0.0), true),
            "combatspeed" => (
                SlotValue::Float(self.melee_attack.map_or(1.0, |a| a.speed)),
                true,
            ),
            "shoveanim" => (SlotValue::Bool(self.shove.is_some_and(|a| a.anim)), false),
            "bshoveaiming" => (SlotValue::Bool(player.aiming && self.shove.is_some()), true),
            "slowingmovement" => (
                SlotValue::Bool(
                    self.shove.is_some_and(|a| a.slowing)
                        || self.melee_attack.is_some_and(|a| a.slowing),
                ),
                true,
            ),
            "hashitreaction" => (
                SlotValue::Bool(self.hit_reaction.is_some() || self.blast_reaction),
                true,
            ),
            "hitreaction" => (
                SlotValue::String(Some(
                    self.hit_reaction
                        .map_or(if self.blast_reaction { "ShotChest" } else { "" }, |r| {
                            r.reaction.as_str()
                        })
                        .into(),
                )),
                false,
            ),
            "frombehind" => (
                SlotValue::Bool(self.hit_reaction.is_some_and(|r| r.from_behind)),
                false,
            ),
            "hitpvp" => (SlotValue::Bool(self.blast_reaction), false),
            "isoverencumbered" => (SlotValue::Bool(false), true),
            "isanimatingbackwards" => (SlotValue::Bool(player.animating_backwards), false),
            "intrees" if self.ai == AiState::Bumped => (SlotValue::Bool(false), true),
            // WeaponType.UNARMED.getType() is the empty string.
            "weapon" => (SlotValue::String(Some(self.equipment_weapon.into())), false),
            "rangedweapon" => (SlotValue::Bool(self.ranged_weapon), false),
            "firemode" => (SlotValue::String(Some(self.firearm_mode.into())), false),
            // Ordinary standing rack, not the separate RackAiming graph; the session's Lua sets its own
            "rackaiming" if !self.session_variables.contains_key("rackaiming") => {
                (SlotValue::Bool(false), false)
            }
            "rangedweaponempty" => (
                SlotValue::Bool(self.firearm_attack.is_some_and(|a| a.request.empty)),
                false,
            ),
            "singleshootspeed" => (
                SlotValue::Float(
                    self.firearm_attack
                        .map_or(1.0, |a| a.request.single_shoot_speed),
                ),
                false,
            ),
            "autoshootspeed" if self.firearm_attack.is_some() => (
                SlotValue::Float(
                    self.firearm_attack
                        .map_or(1.0, |a| a.request.auto_shoot_speed),
                ),
                false,
            ),
            "verticalaimangle" if self.ranged_weapon => {
                (SlotValue::Float(self.firearm_aim_angle), true)
            }
            "recoilvary" => (
                SlotValue::Float(self.firearm_attack.map_or(0.0, |a| a.request.recoil_var_y)),
                false,
            ),
            "shotdone" => (SlotValue::Bool(false), false),
            _ if super::exercise::ExerciseVariables::name(key.trim()).is_some() => {
                (self.exercise.get(key.trim())?.clone(), false)
            }
            _ => {
                let known = player.get_variable(key);
                let name = key.trim().to_ascii_lowercase();
                if let Some(value) = self.grapple.variable(&name) {
                    return Some(AnimationVariableSlot {
                        key: key.to_string(),
                        value,
                        read_only: false,
                    });
                }
                // what the session's Lua set (`request_exercise`), else what an animation set
                let set = self.session_variables.get(&name);
                match set.or_else(|| self.variables.get(&name)) {
                    Some(value) if known.is_none() => (value.clone(), false),
                    _ => return known,
                }
            }
        };
        Some(AnimationVariableSlot {
            key: key.to_string(),
            value,
            read_only,
        })
    }
}

struct View<'a> {
    player: &'a LocalPlayer,
    state: &'a AnimState,
}
impl IAnimationVariableSource for View<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.state.get_variable(self.player, key)
    }

    /// IsoGameCharacter.getSubVariableSource: "GrappledTarget"
    fn get_sub_variable_source(&self, name: &str) -> Option<&dyn IAnimationVariableSource> {
        let g = &self.state.grapple;
        (g.grappling && name.eq_ignore_ascii_case("GrappledTarget")).then_some(&g.other as _)
    }
}

struct Owner<'a> {
    player: &'a mut LocalPlayer,
    state: &'a mut AnimState,
    ctx: &'a mut ActionContext,
    injury_severity: i32,
    attack_block_movements: bool,
}
impl IAnimationVariableSource for Owner<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.ctx
            .get_variable(key)
            .or_else(|| self.state.get_variable(self.player, key))
    }

    /// IsoGameCharacter.getSubVariableSource: "GrappledTarget"
    fn get_sub_variable_source(&self, name: &str) -> Option<&dyn IAnimationVariableSource> {
        let g = &self.state.grapple;
        (g.grappling && name.eq_ignore_ascii_case("GrappledTarget")).then_some(&g.other as _)
    }
}

impl Owner<'_> {
    /// AnimationVariableReference.setVariable for a variable without a typed field here: a name
    /// that already answers through a callback keeps its own value (the slot is read-only),
    /// any other becomes a plain slot.
    fn set_plain_variable(&mut self, name: &str, value: SlotValue) {
        let key = name.trim().to_ascii_lowercase();
        if self.state.variables.contains_key(&key) || self.get_variable(&key).is_none() {
            self.state.variables.insert(key, value);
        }
    }

    /// AnimationVariableReference.setVariable of `$GrappledTarget.<name>`: the host does it on the target
    fn set_grappled_variable(&mut self, source: &str, name: &str, value: &str) {
        let g = &mut self.state.grapple;
        if !g.grappling || !source.eq_ignore_ascii_case("GrappledTarget") {
            return;
        }
        let on = value.eq_ignore_ascii_case("true");
        match name.to_ascii_lowercase().as_str() {
            "bonfloor" => g.other.on_floor = on,
            "fallonfront" => g.other.fall_on_front = on,
            _ => {}
        }
        g.target_sets.push((name.to_string(), value.to_string()));
    }

    /// The sound part of an animation event: IsoGameCharacter.OnAnimEvent_PlaySound for every state, then the state's
    /// own handler (`param` as written).
    fn note_sound(&mut self, name: &str, param: &str, layer: Option<&str>) {
        use super::player_sound_cues::SoundCue;
        let ai = self.state.ai;
        let in_layer = |n: &str| layer.is_some_and(|s| s.eq_ignore_ascii_case(n));
        // SwipeStatePlayer's events come from the layers of its attacks
        let swipe = in_layer("melee")
            || in_layer("stomp")
            || layer.is_some_and(is_shove_state)
            || in_layer("ranged");
        let state = ai as u32;
        let key = if swipe {
            1000 + self.state.attack_serial
        } else if in_layer("ext") || in_layer("sitext") {
            u32::MAX - self.state.ext_serial
        } else {
            state
        };
        let span = match ai {
            AiState::ClimbFence => self.state.fence.as_ref().map(|f| (f.start, f.end)),
            AiState::ClimbWall => self.state.wall_climb.as_ref().map(|f| (f.start, f.end)),
            _ => None,
        };
        let cues = &mut self.state.sound_cues;
        cues.enter(key);
        let file = param.to_string();
        match name {
            "playsound" if !param.is_empty() => cues.push(SoundCue::Play(file)),
            "playsoundnoblend" if !param.is_empty() && !self.state.layer_blending => {
                cues.push(SoundCue::Play(file));
            }
            // PlayerDraggingCorpse.OnAnimEvent_PlayerVoiceSound
            "playervoicesound" if ai == AiState::DraggingCorpse => {
                if param.eq_ignore_ascii_case("CorpseDragging") {
                    self.state.grunt_counter += 1;
                    if self.state.grunt_counter < 4 {
                        return;
                    }
                    self.state.grunt_counter = 0;
                }
                cues.push(SoundCue::Voice {
                    suffix: file,
                    restart: true,
                });
            }
            "playervoicesound" => cues.voice(param, swipe),
            "playswingsound" if swipe => cues.swing(param),
            "playclicksound" | "weaponemptycheck" if swipe => cues.push(SoundCue::Click),
            "playcollidesound" if ai == AiState::CollideWall => cues.push(SoundCue::Collide(file)),
            "playwindowsound" if ai == AiState::ClimbWindow => cues.push(SoundCue::Window(file)),
            "deathsound" if ai == AiState::HitReaction && !self.state.playing_death_sound => cues
                .push(SoundCue::Voice {
                    suffix: "DeathEaten".into(),
                    restart: false,
                }),
            "playfencesound" | "playtripsound" => {
                let Some((start, end)) = span else { return };
                let high = ai == AiState::ClimbWall;
                match (name, high) {
                    ("playfencesound", true) => {
                        cues.push(SoundCue::FenceHigh { file, start, end });
                    }
                    ("playfencesound", false) => cues.push(SoundCue::FenceLow { file, start, end }),
                    (_, false) => cues.push(SoundCue::Trip { file, start, end }),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// IsoGameCharacter.DoFootstepSound:5603-5670. No shoes, no ghost,
    /// no FMOD; preserve the world-noise RNG draw and expose the sound to the scene.
    fn footstep(&mut self, kind: &str, rand: &mut RandAbstract<Random>) -> Result<(), String> {
        if self.player.current_square.is_none() {
            return Ok(());
        }
        let mut volume = match kind {
            "sneak_walk" => 0.2f32,
            "sneak_run" | "walk" => 0.5,
            "run" => 1.3,
            "sprint" => 1.8,
            "strafe" => {
                if self.player.sneaking {
                    0.2
                } else {
                    0.3
                }
            }
            _ => return Err(not_ported(&format!("player footstep kind {kind}"))),
        };
        volume *= 1.4;
        if self.player.has_trait("Graceful") {
            volume *= 0.6;
        }
        if self.player.has_trait("Clumsy") {
            volume *= 1.2;
        }
        volume *= 0.5;
        volume *= match self.player.perk_level("Lightfoot") {
            1 => 0.9,
            2 => 0.79,
            3 => 0.71,
            4 => 0.65,
            5 => 0.59,
            6 => 0.52,
            7 => 0.45,
            8 => 0.37,
            9 => 0.3,
            10 => 0.2,
            _ => 0.99,
        };
        let nimble = match self.player.perk_level("Nimble") {
            1 => 1.1,
            2 => 1.14,
            3 => 1.18,
            4 => 1.22,
            5 => 1.26,
            6 => 1.3,
            7 => 1.34,
            8 => 1.38,
            9 => 1.42,
            10 => 1.5,
            _ => 1.0,
        };
        volume *= 2.0 - nimble;
        if self.player.sneaking {
            let sneak = match self.player.perk_level("Sneak") {
                1 => 0.9,
                2 => 0.8,
                3 => 0.75,
                4 => 0.7,
                5 => 0.65,
                6 => 0.6,
                7 => 0.55,
                8 => 0.5,
                9 => 0.45,
                10 => 0.4,
                _ => 0.95,
            };
            volume *= sneak * 1.2;
        }
        if volume <= 0.0 {
            return Ok(());
        }
        let mut radius = (volume * 10.0).ceil() as i32;
        if self.player.sneaking {
            radius = radius.max(1);
        }
        if self.state.indoors {
            radius = (radius as f32 * 0.5) as i32;
        }
        let chance = if self.player.sneaking {
            (4 + self.player.perk_level("Lightfoot")).min(12)
        } else {
            2
        };
        let world_sound_radius = (rand.next(chance) == 0).then_some(radius);
        let p = &self.player.base.moving;
        self.state.footsteps.push(PlayerFootstep {
            kind: kind.to_string(),
            position: (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32),
            volume,
            world_sound_radius,
        });
        Ok(())
    }
}

impl AnimatorOwner for Owner<'_> {
    fn is_player_ready(&self) -> bool {
        true
    }

    fn note_layer_blending(&mut self, blending: bool) {
        self.state.layer_blending = blending;
    }

    fn grapple(&mut self) -> Option<&mut super::grapple::Grapple> {
        Some(&mut self.state.grapple)
    }

    fn on_anim_event(
        &mut self,
        _layer_depth: i32,
        layer_state_name: Option<&str>,
        _track: Option<&AnimationTrack>,
        event: &AnimEvent,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let Some(name) = event.event_name.as_deref().filter(|n| !n.trim().is_empty()) else {
            return Ok(());
        };
        if matches!(self.state.ai, AiState::Fitness | AiState::ForceOpen)
            || name.eq_ignore_ascii_case("GrapplerLetGo")
            || self.state.session_action()
        {
            // IsoPlayer.OnAnimEvent also gives every event to the first timed action
            self.state.exercise_events.push((
                name.to_string(),
                event.parameter_value.clone().unwrap_or_default(),
            ));
        }
        if matches!(&event.kind, AnimEventKind::FlagWhileAlive { variable_reference, .. } if variable_reference.name.eq_ignore_ascii_case("ShoveAnim"))
            && layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("shoveAim"))
        {
            self.ctx.report_event_for_state(layer_state_name, name);
            return Ok(());
        }
        // Global SetVariable handler, then state animation event. Only the
        // two original success-clip writes are admitted here.
        if let AnimEventKind::SetVariable {
            variable_reference,
            set_variable_value,
        } = &event.kind
        {
            // IsoGameCharacter.OnAnimEvent_SetVariable is a global handler:
            // the callback writes the bool even on an outgoing track.
            // BumpStaggered does not itself clear BumpType or movement block;
            // BumpedState.execute reads the updated bool on the next tick.
            let key = variable_reference.name.to_ascii_lowercase();
            if let Some(source) = &variable_reference.sub_variable_source_name {
                self.set_grappled_variable(source, &variable_reference.name, set_variable_value);
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if key == "isanimatingbackwards" {
                self.player.animating_backwards = set_variable_value.eq_ignore_ascii_case("true");
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if let Some(n) = super::exercise::ExerciseVariables::name(&key) {
                // AnimationVariableReference.setVariable: the value as it is written
                let value = SlotValue::String(Some(set_variable_value.clone()));
                self.state.exercise.set(n, Some(value));
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("ranged"))
                && ((key == "zombiehitreaction" && set_variable_value == "Shot")
                    || key == "shotdone")
            {
                // SwipeStatePlayer.OnAnimEvent_SetVariable retains ShotDone
                // only for weapons requiring a rack after each shot; handgun
                // admission currently covers the self-loading pistol.
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if key == "zombiehitreaction"
                && layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("stomp"))
                && set_variable_value == "Floor"
            {
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if key == "zombiehitreaction"
                && layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("melee"))
            {
                if let Some(a) = self.state.melee_attack.as_mut() {
                    a.reaction = match set_variable_value.as_str() {
                        "HeadLeft" => "HeadLeft",
                        "HeadRight" => "HeadRight",
                        "HeadBack" => "HeadBack",
                        "HeadTop" => "HeadTop",
                        "Uppercut" => "Uppercut",
                        "HeadForward" => "HeadForward",
                        "BodyLeft" => "BodyLeft",
                        "BodyRight" => "BodyRight",
                        "Floor" => "Floor",
                        "Chainsaw" => "Chainsaw",
                        "HitSpearDeath1" => "HitSpearDeath1",
                        _ => {
                            return Err(not_ported(&format!(
                                "melee hit reaction {set_variable_value}"
                            )))
                        }
                    };
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if matches!(
                key.as_str(),
                "blandanimfinished"
                    | "fallonfront"
                    | "bknockeddown"
                    | "bgetupfromfall"
                    | "bonfloor"
                    | "banimend"
            ) {
                let value = set_variable_value.eq_ignore_ascii_case("true");
                if !value && !set_variable_value.eq_ignore_ascii_case("false") {
                    return Err(not_ported(&format!(
                        "non-boolean landing event {}",
                        variable_reference.name
                    )));
                }
                match key.as_str() {
                    "blandanimfinished" => self.state.land_anim_finished = Some(value),
                    "fallonfront" => self.state.fall_on_front = value,
                    "bknockeddown" => self.state.knocked_down = value,
                    "bgetupfromfall" => self.state.get_up_from_fall = Some(value),
                    "bonfloor" => self.player.on_floor = value,
                    "banimend" => self.state.ground_anim_end = Some(value),
                    _ => unreachable!(),
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if matches!(
                key.as_str(),
                "bumpdone" | "bumpstaggered" | "bumpfallanimfinished"
            ) {
                let value = set_variable_value.eq_ignore_ascii_case("true");
                if !value && !set_variable_value.eq_ignore_ascii_case("false") {
                    return Err(not_ported(&format!(
                        "non-boolean bump event {}",
                        variable_reference.name
                    )));
                }
                match key.as_str() {
                    "bumpdone" => self.state.bump_done = value,
                    "bumpstaggered" => self.state.bump_staggered = value,
                    _ => self.state.bump_fall_finished = Some(value),
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if variable_reference
                .name
                .eq_ignore_ascii_case("requiresSlowIdleBlend")
                && matches!(set_variable_value.as_str(), "true" | "false")
            {
                self.state.requires_slow_idle_blend = Some(set_variable_value == "true");
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if self.state.ai == AiState::ClimbWall
                && matches!(set_variable_value.as_str(), "true" | "false")
                && matches!(
                    key.as_str(),
                    "climbfencestarted"
                        | "climbfencefinished"
                        | "climbfencestruggle"
                        | "climbfencereadytorun"
                )
            {
                let value = set_variable_value == "true";
                let wall = self
                    .state
                    .wall_climb
                    .as_mut()
                    .ok_or("missing wall climb params")?;
                match key.as_str() {
                    "climbfencestarted" => wall.started = value,
                    "climbfencefinished" => wall.finished = value,
                    "climbfencestruggle" => wall.struggle = value,
                    "climbfencereadytorun" => self.state.wall_ready_to_run = value,
                    _ => {
                        return Err(not_ported(&format!(
                            "wall climb animation variable {}",
                            variable_reference.name
                        )))
                    }
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if self.state.ai == AiState::ClimbFence
                && set_variable_value == "true"
                && matches!(key.as_str(), "climbfencestarted" | "climbfencefinished")
            {
                let fence = self
                    .state
                    .fence
                    .as_mut()
                    .ok_or("missing active fence params")?;
                match variable_reference.name.to_ascii_lowercase().as_str() {
                    "climbfencestarted" => fence.started = true,
                    "climbfencefinished" => fence.finished = true,
                    _ => {
                        return Err(not_ported(&format!(
                            "fence animation variable {}",
                            variable_reference.name
                        )))
                    }
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            if self.state.ai == AiState::ClimbWindow
                && set_variable_value == "true"
                && matches!(
                    key.as_str(),
                    "climbwindowstarted" | "climbwindowend" | "climbwindowfinished"
                )
            {
                let w = self
                    .state
                    .window
                    .as_mut()
                    .ok_or("missing active window params")?;
                match variable_reference.name.to_ascii_lowercase().as_str() {
                    "climbwindowstarted" => w.span.started = true,
                    "climbwindowend" => w.climb_end = true,
                    "climbwindowfinished" => w.span.finished = true,
                    _ => {
                        return Err(not_ported(&format!(
                            "window animation variable {}",
                            variable_reference.name
                        )))
                    }
                }
                self.ctx.report_event_for_state(layer_state_name, name);
                return Ok(());
            }
            // Any other variable, and the ones above whose attack or climb is already over
            // (the tail of a swing cut by a hit): the slot takes the value, nothing else happens.
            if key == "attackanim" {
                // IsoPlayer.setAttackAnim
                let value = set_variable_value.eq_ignore_ascii_case("true");
                if let Some(a) = self.state.melee_attack.as_mut() {
                    a.anim = value;
                }
                if let Some(a) = self.state.firearm_attack.as_mut() {
                    a.anim = value;
                }
            } else {
                self.set_plain_variable(
                    &variable_reference.name,
                    SlotValue::String(Some(set_variable_value.clone())),
                );
            }
            self.ctx.report_event_for_state(layer_state_name, name);
            return Ok(());
        }
        if matches!(&event.kind, AnimEventKind::FlagWhileAlive { .. }) {
            // The layer sets the flag (set_variable_bool); no state listens to the event itself.
            self.ctx.report_event_for_state(layer_state_name, name);
            return Ok(());
        }
        self.note_sound(
            &name.to_ascii_lowercase(),
            event.parameter_value.as_deref().unwrap_or(""),
            layer_state_name,
        );
        // IsoGameCharacter.OnAnimEvent: handler, ActionContext.reportEvent, then AI state's event.
        // Idle and PlayerMovementState have no additional gameplay event in this asset subset.
        match name.to_ascii_lowercase().as_str() {
            "pushawayzombie" | "defend" => {
                // Java dispatches these events to PlayerHitReactionState,
                // not to the outgoing state's handler. Never select a new
                // nearest zombie in the consumer of this contact.
                if self.state.ai == AiState::HitReaction {
                    if let Some(request) = self.state.hit_reaction {
                        let kind = if name.eq_ignore_ascii_case("Defend") {
                            PlayerHitReactionContactKind::Defend
                        } else {
                            PlayerHitReactionContactKind::PushAwayZombie
                        };
                        self.state
                            .hit_reaction_contacts
                            .push(PlayerHitReactionContact {
                                attacker: request.attacker,
                                kind,
                            });
                    }
                }
            }
            "deathsound" if self.state.ai == AiState::HitReaction => {
                // PlayerHitReactionState.animEvent: latch DeathEaten voice once.
                // DummyCharacterSoundEmitter.playVocals returns zero.
                if self.state.hit_reaction.is_some() {
                    self.state.playing_death_sound = true;
                }
            }
            "death" if self.state.ai == AiState::HitReaction => {
                // PlayerHitReactionState.animEvent: only with attackedBy zombie.
                if self.state.hit_reaction.is_some() {
                    self.player.on_floor = true;
                    self.player.base.health = 0.0;
                    self.player.body_damage.overall_body_health = 0.0;
                }
            }
            "turnaround_flipskeleton"
                if self.state.ai == AiState::DraggingCorpse
                    || layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("climbwindow")) =>
            {
                let track = _track.ok_or("missing skeleton flip track")?;
                let bone = event
                    .parameter_value
                    .as_deref()
                    .ok_or("missing skeleton flip bone")?;
                let dir = self.player.base.forward_direction;
                self.player.base.set_forward_direction(-dir.x, -dir.y)?;
                self.state.skeleton_flips.push((track.id, bone.to_owned()));
            }
            "climbwindowobstacle"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("climbwindow")) =>
            {
                // Original state has no handler for this loop-end event.
            }
            "footstep" => self.footstep(event.parameter_value.as_deref().unwrap_or(""), rand)?,
            "damagewhileintrees" => {
                let scratched = super::player_collision::damage_while_in_trees(
                    self.player,
                    rand,
                    self.injury_severity,
                )?;
                if scratched.is_some() {
                    self.state.sound_cues.voice_always("PainFromScratch");
                }
            }
            "fallonfront" | "fallonback" if self.state.ai == AiState::KnockedDown => {
                self.state.fall_on_front = event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
            }
            "fallonfront" | "fallonback" if self.state.ai == AiState::Bumped => {
                let value = event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
                if name.eq_ignore_ascii_case("FallOnFront") {
                    self.state.fall_on_front = value;
                }
                self.player.on_floor = value;
            }
            "playcollidesound"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("collide")) =>
            {
                let _ = rand.next_long(i64::MAX);
            }
            "playervoicesound"
                if matches!(
                    event.parameter_value.as_deref(),
                    Some("PainFromFallLow" | "PainFromRunIntoWall")
                ) =>
            {
                if self.state.ai.is_collision_reaction() {
                    self.state.collision_voice = Some(true);
                }
                if self.state.ai == AiState::ClimbFence {
                    if let Some(f) = self.state.fence.as_mut() {
                        f.voice_played = true;
                    }
                }
            }
            "playsound"
                if matches!(
                    event.parameter_value.as_deref(),
                    Some(
                        "FallLight"
                            | "FallHeavy"
                            | "BodyHitGround"
                            | "LandHeavy"
                            | "LandHeavyFromFall"
                            | "LandDeathFromFall"
                    )
                ) =>
            {
                let _ = rand.next_long(i64::MAX);
            }
            "activeanimfinishing"
                if self.state.ai == AiState::SmashWindow
                    && layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("smashwindow")) =>
            {
                self.state
                    .window
                    .as_mut()
                    .ok_or("missing smash window params")?
                    .operating = false;
            }
            "attackcollisioncheck"
            | "attackanim"
            | "playclicksound"
            | "weaponemptycheck"
            | "shotdone"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("ranged")) =>
            {
                if let Some(a) = self.state.firearm_attack.as_mut() {
                    let param = event.parameter_value.as_deref().unwrap_or("");
                    let kind = match name.to_ascii_lowercase().as_str() {
                        "attackcollisioncheck"
                            if param.eq_ignore_ascii_case("Shot") && !a.request.empty =>
                        {
                            Some(FirearmContactKind::Shot)
                        }
                        // FirearmEmptySingle emits both playClickSound and
                        // WeaponEmptyCheck; inventory receives one dry contact.
                        "playclicksound" | "weaponemptycheck" if a.request.empty => {
                            Some(FirearmContactKind::DryFire)
                        }
                        "attackanim" => {
                            a.anim = param.eq_ignore_ascii_case("true");
                            None
                        }
                        "shotdone" => None,
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        if !a.contacted {
                            a.contacted = true;
                            self.state.firearm_contacts.push(FirearmContact {
                                item: a.request.item,
                                native_id: a.request.native_id,
                                kind,
                            });
                        }
                    }
                }
            }
            "loadfinished" | "unloadfinished" | "rackbullet" | "rackingfinished"
            | "playreloadsound" | "insertbullet" | "removebullet" | "insertbulletsound"
            | "removebulletsound"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("actions")) =>
            {
                if let Some(a) = self.state.firearm_action.as_mut().filter(|a| !a.finishing) {
                    // The original Lua plays the magazine event's fixed
                    // sound only while a round is still transferable and
                    // before this loop has already transferred one.
                    if a.remaining > 0
                        && !a.contacted
                        && matches!(
                            (name.to_ascii_lowercase().as_str(), a.request.kind),
                            ("insertbulletsound", FirearmActionKind::LoadBullets)
                                | ("removebulletsound", FirearmActionKind::UnloadBullets)
                        )
                    {
                        let _ = rand.next(i32::MAX); // DummyCharacterSoundEmitter.playSound
                    }
                    let (kind, finished) =
                        match (name.to_ascii_lowercase().as_str(), a.request.kind) {
                            ("loadfinished", FirearmActionKind::InsertMagazine) => {
                                (Some(FirearmActionContactKind::InsertMagazine), true)
                            }
                            ("unloadfinished", FirearmActionKind::EjectMagazine) => {
                                (Some(FirearmActionContactKind::EjectMagazine), true)
                            }
                            ("rackbullet", FirearmActionKind::Rack) => {
                                (Some(FirearmActionContactKind::Rack), false)
                            }
                            ("rackingfinished", FirearmActionKind::Rack) => (None, true),
                            ("insertbullet", FirearmActionKind::LoadBullets) if a.remaining > 0 => {
                                (Some(FirearmActionContactKind::InsertBullet), false)
                            }
                            ("removebullet", FirearmActionKind::UnloadBullets)
                                if a.remaining > 0 =>
                            {
                                (Some(FirearmActionContactKind::RemoveBullet), false)
                            }
                            ("loadfinished", FirearmActionKind::LoadBullets)
                            | ("unloadfinished", FirearmActionKind::UnloadBullets) => {
                                (None, a.remaining == 0)
                            }
                            _ => (None, false),
                        };
                    let request = a.request;
                    if let Some(kind) = kind {
                        if !a.contacted {
                            a.contacted = true;
                            if a.magazine() {
                                a.remaining -= 1;
                            }
                            self.state
                                .firearm_action_contacts
                                .push(FirearmActionContact {
                                    item: request.item,
                                    native_id: request.native_id,
                                    kind,
                                });
                        }
                    }
                    if finished {
                        self.state
                            .firearm_action_contacts
                            .push(FirearmActionContact {
                                item: request.item,
                                native_id: request.native_id,
                                kind: FirearmActionContactKind::Finished,
                            });
                        a.finishing = true;
                    }
                }
            }
            // Outgoing magazine track events can arrive after the actions
            // layer has lost its state. The original timed-action queue
            // has no owner at this point; never mutate or play its sounds.
            "insertbullet" | "removebullet" | "insertbulletsound" | "removebulletsound" => {}
            "attackcollisioncheck"
            | "attackanim"
            | "blockmovement"
            | "setmeleedelay"
            | "playswingsound"
            | "playervoicesound"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("melee")) =>
            {
                let param = event.parameter_value.as_deref().unwrap_or("");
                if let Some(a) = self.state.melee_attack.as_mut() {
                    match name.to_ascii_lowercase().as_str() {
                        "attackcollisioncheck"
                            if matches!(
                                param.to_ascii_lowercase().as_str(),
                                "meleeswing"
                                    | "meleestab"
                                    | "meleetofloor"
                                    | "meleestabtofloor"
                                    | "spearstab"
                            ) =>
                        {
                            if !a.attacked {
                                a.attacked = true;
                                self.state.melee_contacts.push(MeleeContact {
                                    floor_target: a.request.floor_target,
                                    item: a.request.item,
                                    native_id: a.request.native_id,
                                    critical: a.critical,
                                    reaction: a.reaction,
                                });
                            }
                        }
                        "attackanim" => a.anim = param.eq_ignore_ascii_case("true"),
                        "blockmovement" if self.attack_block_movements => {
                            a.slowing = param.eq_ignore_ascii_case("true")
                        }
                        "blockmovement" => {}
                        "setmeleedelay" => {
                            self.state.melee_delay = param
                                .parse::<f32>()
                                .map_err(|_| "invalid melee delay")?
                                .max(0.0)
                        }
                        "playswingsound" => {
                            let _ = rand.next_long(i64::MAX);
                        }
                        "playervoicesound" => {}
                        _ => return Err(not_ported("unsupported melee animation event")),
                    }
                }
            }
            "attackcollisioncheck" | "stompanim" | "setmeleedelay" | "playervoicesound"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("stomp")) =>
            {
                let param = event.parameter_value.as_deref().unwrap_or("");
                if let Some(a) = self.state.stomp.as_mut() {
                    match name.to_ascii_lowercase().as_str() {
                        "attackcollisioncheck" if param == "Stomp" => {
                            if !a.attacked {
                                a.attacked = true;
                                self.state.stomp_contacts.push(a.target);
                            }
                        }
                        "stompanim" => a.anim = param.eq_ignore_ascii_case("true"),
                        "setmeleedelay" => {
                            self.state.melee_delay = param
                                .parse::<f32>()
                                .map_err(|_| "invalid stomp delay")?
                                .max(0.0)
                        }
                        "playervoicesound" if param == "MeleeStomp" => {}
                        _ => return Err(not_ported("unsupported stomp animation event")),
                    }
                }
            }
            "attackcollisioncheck" | "shoveanim" | "blockmovement" | "setmeleedelay"
                if layer_state_name.is_some_and(is_shove_state) =>
            {
                // ShoveDefault.xml and SwipeStatePlayer.animEvent.
                let param = event.parameter_value.as_deref().unwrap_or("");
                if name.eq_ignore_ascii_case("setmeleedelay") {
                    self.state.melee_delay = param
                        .parse::<f32>()
                        .map_err(|_| "invalid SetMeleeDelay")?
                        .max(0.0);
                } else if let Some(attack) = self.state.shove.as_mut() {
                    match name.to_ascii_lowercase().as_str() {
                        "attackcollisioncheck" if param.eq_ignore_ascii_case("Shove") => {
                            if !attack.attacked {
                                attack.attacked = true;
                                self.state.shove_contacts.push(attack.critical);
                            }
                        }
                        "shoveanim" => attack.anim = param.eq_ignore_ascii_case("true"),
                        "blockmovement" if self.attack_block_movements => {
                            attack.slowing = param.eq_ignore_ascii_case("true")
                        }
                        "blockmovement" => {}
                        _ => return Err(not_ported("unsupported shove collision event")),
                    }
                }
            }
            "playervoicesound" if event.parameter_value.as_deref() == Some("MeleeShove") => {
                // DummyCharacterSoundEmitter.playVocals has no RNG draw.
            }
            "attackcollisioncheck" if self.state.ai == AiState::SmashWindow => {
                let w = self
                    .state
                    .window
                    .as_mut()
                    .ok_or("missing smash window params")?;
                // SmashWindowState.animEvent acts on the actual collision event, before finishing.
                if !w.smashed_it && w.target_present && w.operating {
                    w.smashed_it = true;
                    // IsoWindow.addBrokenGlass -> IsoBrokenGlass constructor runs
                    // before the hand injury, using the same original Rand.
                    let floor_glass = w.spawn_floor_glass.then(|| rand.next(4) as u8);
                    if w.car.is_some() {
                        self.state.car_blows += 1;
                    } else {
                        self.state.window_mutation = Some((
                            w.span.start,
                            w.span.end,
                            WindowMutation::Smash { floor_glass },
                        ));
                    }
                    // isNotHoldingHandWeapon
                    let inv = &self.player.inventory;
                    let e = inv.equipment();
                    let armed = [e.primary(), e.secondary()].into_iter().flatten().any(|i| {
                        use crate::zombie::inventory::runtime::item::Kind;
                        let kind = inv.items().get(i).map(|i| &i.kind);
                        matches!(kind, Some(Kind::WindowTool | Kind::HandWeapon(_)))
                    });
                    if !armed {
                        let fast = self.player.has_trait("FastHealer");
                        let slow = self.player.has_trait("SlowHealer");
                        self.player.body_damage.set_scratched_window(
                            rand,
                            fast,
                            slow,
                            self.injury_severity,
                        )?;
                        // DummyCharacterSoundEmitter.playVocals has no RNG draw.
                        self.state.sound_cues.voice_always("PainFromGlassCut");
                    }
                }
            }
            "attackcollisioncheck" if _track.is_some_and(|t| t.name == "Bob_WindowSmash") => {
                // Outgoing smash animation after the operation was cancelled.
            }
            "activeanimlooped"
            | "activeanimfinished"
            | "activeanimfinishing"
            | "nonloopedanimfadeout"
            | "noanimconditionspass" => {}
            "windowanimlooped"
            | "windowopenattempt"
            | "windowstrugglesound"
            | "windowopensuccess"
            | "windowclosesuccess" => {
                // State animEvent ignores callbacks from outgoing layers
                // once the active operation has ended/cancelled.
                if matches!(self.state.ai, AiState::OpenWindow | AiState::CloseWindow) {
                    let w = self.state.window.as_mut().ok_or("missing window params")?;
                    if w.operating && !w.target_present {
                        w.operating = false;
                    } else if w.operating {
                        let parameter = event.parameter_value.as_deref().unwrap_or("");
                        match name.to_ascii_lowercase().as_str() {
                            "windowanimlooped" if parameter.eq_ignore_ascii_case("start") => {
                                w.outcome = Some(if w.kind == AiState::OpenWindow {
                                    open_window_start(w.locked, w.permanent, w.exterior)
                                } else {
                                    WindowAttempt::Success
                                });
                            }
                            "windowanimlooped" => {
                                if w.stop_after
                                    .is_some_and(|stop| parameter.eq_ignore_ascii_case(stop))
                                {
                                    w.operating = false;
                                }
                            }
                            "windowopenattempt" if w.kind == AiState::OpenWindow => {
                                // IsoGameCharacter.exert applies the Jogger trait before Stats.remove.
                                let mut exertion =
                                    open_window_exertion(self.player.perk_level("Fitness"));
                                if self.player.has_trait("Jogger") {
                                    exertion *= 0.9;
                                }
                                self.player.stats.remove(CharacterStat::Endurance, exertion);
                                let result = open_window_attempt(
                                    self.player.perk_level("Strength"),
                                    self.player.has_trait("Burglar"),
                                    w.locked,
                                    w.permanent,
                                    w.exterior,
                                    |bound| rand.next(bound),
                                );
                                match result {
                                    WindowAttempt::Struggle => {} // Original leaves the existing outcome unchanged.
                                    WindowAttempt::Success => w.outcome = Some(result),
                                    WindowAttempt::Fail => {
                                        w.outcome = Some(result);
                                        w.stop_after = Some("fail");
                                    }
                                    WindowAttempt::BreakLock => {
                                        self.state.sound_cues.play("BreakLockOnWindow");
                                        // DummyCharacterSoundEmitter.playSound(String, IsoObject).
                                        let _ = rand.next(i32::MAX);
                                        w.permanent = true;
                                        w.target_present = false;
                                        w.outcome = Some(WindowAttempt::Fail);
                                        w.stop_after = Some("fail");
                                        self.state.window_mutation = Some((
                                            w.span.start,
                                            w.span.end,
                                            WindowMutation::BreakLock,
                                        ));
                                    }
                                }
                            }
                            "windowstrugglesound" if w.kind == AiState::OpenWindow => {
                                if w.outcome == Some(WindowAttempt::Struggle) {
                                    self.state.sound_cues.play("WindowIsLocked");
                                    // IsoGameCharacter.playSound uses the Dummy emitter's int draw.
                                    let _ = rand.next(i32::MAX);
                                }
                            }
                            "windowopensuccess" if w.kind == AiState::OpenWindow => {
                                if w.stop_after != Some("success") {
                                    self.state.window_mutation = Some((
                                        w.span.start,
                                        w.span.end,
                                        WindowMutation::Toggle { open: true },
                                    ));
                                    w.locked = false;
                                }
                                w.stop_after = Some("success");
                            }
                            "windowclosesuccess" if w.kind == AiState::CloseWindow => {
                                if w.stop_after != Some("success") {
                                    self.state.window_mutation = Some((
                                        w.span.start,
                                        w.span.end,
                                        WindowMutation::Toggle { open: false },
                                    ));
                                    w.locked = false;
                                }
                                w.stop_after = Some("success");
                            }
                            _ => {} // Other window-state callbacks are ignored by the original.
                        }
                    }
                }
            }
            "playervoicesound" if event.parameter_value.as_deref() == Some("ClimbWindow") => {
                if self.state.ai == AiState::ClimbWindow {
                    self.state
                        .window
                        .as_mut()
                        .ok_or("missing window params")?
                        .span
                        .voice_played = true;
                }
            }
            "playsound"
                if matches!(
                    event.parameter_value.as_deref(),
                    Some("OpenWindow" | "CloseWindow" | "ClimbThroughWindow" | "Hammering")
                ) =>
            {
                let _ = rand.next_long(i64::MAX);
            }
            "playfencesound" if self.state.ai == AiState::ClimbWall => {
                // Unlike low fences, ClimbOverWallState invokes its emitter
                // directly even with DummySoundManager.
                let _ = rand.next_long(i64::MAX);
            }
            "playervoicesound"
                if self.state.ai == AiState::ClimbWall
                    && event.parameter_value.as_deref() == Some("JumpHigh") =>
            {
                self.state
                    .wall_climb
                    .as_mut()
                    .ok_or("missing wall climb params")?
                    .voice_played = true;
            }
            "vaultoverstarted" if self.state.ai == AiState::ClimbFence => {
                if self.state.fence.is_some_and(|f| f.vault_fall) {
                    self.ctx.report_event("EventFallClimb");
                    self.state.bump_done = true;
                    self.state.fall_on_front = true;
                }
            }
            "setcollidable" | "playtripsound"
                if layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("climbfence")) =>
            {
                // State collision span is bounded independently of the stored
                // COLLIDABLE parameter; the dummy SoundManager has no listener.
            }
            "fallenonknees" | "vaultsprintfalllanded" if self.state.ai == AiState::ClimbFence => {
                super::player_collision::fallen_on_knees(self.player, rand, self.injury_severity)?;
            }
            "playfencesound"
                if self.state.ai == AiState::ClimbFence
                    && event.parameter_value.as_deref() == Some("ClimbOverFenceLow") =>
            {
                // DummySoundManager.isListenerInRange returns false.
            }
            "playervoicesound"
                if self.state.ai == AiState::ClimbFence
                    && matches!(
                        event.parameter_value.as_deref(),
                        Some("JumpLow" | "JumpHigh")
                    ) =>
            {
                // Original sets a latch, then DummyCharacterSoundEmitter.playVocals returns 0.
                self.state
                    .fence
                    .as_mut()
                    .ok_or("missing active fence params")?
                    .voice_played = true;
            }
            "playervoicesound"
                if self.state.ai == AiState::Fitness
                    || layer_state_name.is_some_and(|s| s.eq_ignore_ascii_case("fitness")) =>
            {
                // FitnessState.animEvent: the voice is a sound cue
            }
            // PlayerSitOnGroundState.animEvent
            "sitgroundstarted" => {
                if self.state.ai == AiState::SitOnGround {
                    let idle = SlotValue::String(Some("Idle".into()));
                    self.state
                        .set_shared("sitgroundstarted", Some(SlotValue::Bool(true)));
                    self.state.set_shared("sitgroundanim", Some(idle));
                }
            }
            // PlayerSitOnFurnitureState.animEvent
            "sitonfurniturestarted" => {
                if self.state.ai == AiState::SitOnFurniture {
                    let on = Some(SlotValue::Bool(true));
                    self.state.set_shared("sitonfurniturestarted", on);
                }
            }
            "playsitdownsound" => {
                if let (AiState::SitOnFurniture, Some(seat)) = (self.state.ai, &self.state.seat) {
                    let sound = format!("SitDown{}", seat.material);
                    self.state.sound_cues.play(&sound);
                    let _ = rand.next_long(i64::MAX);
                }
            }
            // PlayerExtState.animEvent
            "extfinishing" => {
                if self.state.ext {
                    let off = Some(SlotValue::Bool(false));
                    self.state.set_shared("extplaying", off);
                }
            }
            // PlayerEmoteState.OnAnimEvent_EmoteFinishing
            "emotefinishing" => {
                if self.state.emote {
                    let off = Some(SlotValue::Bool(false));
                    self.state.set_shared("emoteplaying", off);
                }
            }
            "playsound" if event.parameter_value.as_deref() == Some("ExerciseBurpees") => {
                let _ = rand.next_long(i64::MAX);
            }
            "playsound"
                if event.parameter_value.as_deref() == Some("LandLight")
                    && (matches!(
                        self.state.ai,
                        AiState::ClimbFence | AiState::ClimbWindow | AiState::Falling
                    ) || layer_state_name.is_some_and(|s| {
                        s.eq_ignore_ascii_case("climbFence")
                            || s.eq_ignore_ascii_case("climbwindow")
                            || s.eq_ignore_ascii_case("falling")
                    })) =>
            {
                // Global PlaySound uses DummyCharacterSoundEmitter.playSoundImpl.
                // Unlike playVocals this allocates a random long sound handle.
                let _ = rand.next_long(i64::MAX);
            }
            "attackanim"
            | "attackcollisioncheck"
            | "blockmovement"
            | "blockturn"
            | "pistolwhipanim"
            | "playswingsound"
            | "setmeleedelay"
            | "shoveanim"
            | "stompanim"
                if !layer_state_name.is_some_and(|s| {
                    ["melee", "shove", "stomp"]
                        .iter()
                        .any(|swipe| s.to_ascii_lowercase().starts_with(swipe))
                }) =>
            {
                // The tail of a swing cut by a hit or death: only SwipeStatePlayer listens to these
                // (StateMachine.stateAnimEvent gives them to the current state, which has no listener).
            }
            "playsound"
                if event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|f| !f.is_empty()) =>
            {
                // IsoGameCharacter.OnAnimEvent_PlaySound listens in every state and layer
                let _ = rand.next_long(i64::MAX);
            }
            "playsoundnoblend" => {
                // IsoGameCharacter.OnAnimEvent_PlaySoundNoBlend
                let file = event.parameter_value.as_deref();
                if !self.state.layer_blending && file.is_some_and(|f| !f.is_empty()) {
                    let _ = rand.next_long(i64::MAX);
                }
            }
            "fallonfront" => {
                // IsoGameCharacter.OnAnimEvent_FallOnFront, also in every state
                self.state.fall_on_front = event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
            }
            "setonfloor" => {
                self.player.on_floor = event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
            }
            "setknockeddown" => {
                self.state.knocked_down = event
                    .parameter_value
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"));
            }
            // IsoGameCharacter.OnAnimEvent_GrapplerLetGo; the Lua event is the session's
            "grapplerletgo" => {
                let result = event.parameter_value.as_deref().unwrap_or_default();
                self.state.grapple.let_go_of_grappled(result);
            }
            "setsharedgrappletype" => {
                let kind = event.parameter_value.as_deref().unwrap_or_default();
                self.state.grapple.set_shared_type(kind);
            }
            // IsoGameCharacter.OnAnimEvent_TurnAround(instant)
            "turnaround" => {
                let g = &mut self.state.grapple;
                let dir = g.turned.unwrap_or(self.player.base.forward_direction);
                let dir = Vector2::new(-dir.x, -dir.y);
                self.player.base.set_forward_direction(dir.x, dir.y)?;
                let instant = event.parameter_value.as_deref();
                g.turned = instant
                    .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                    .then_some(dir);
            }
            // IsoPlayer.OnAnimEvent_GrapplerPlayRandomGrunt
            "grapplerrandomgrunt" => {
                if rand.next(100) < self.state.grunt_chance {
                    self.state.grunt_chance = 15;
                    let list = event.parameter_value.as_deref().unwrap_or_default();
                    let sounds: Vec<&str> = list.split(',').collect();
                    let sound = sounds[rand.next_range(0, sounds.len() as i32) as usize];
                    self.state
                        .sound_cues
                        .push(super::player_sound_cues::SoundCue::Voice {
                            suffix: sound.to_string(),
                            restart: true,
                        });
                } else {
                    self.state.grunt_chance += 5;
                }
            }
            "turnaround_flipskeleton" | "clearvariable" => {
                return Err(not_ported(&format!(
                    "player locomotion animation event {name}"
                )))
            }
            // AnimEventBroadcaster and StateMachine.stateAnimEvent: an event nobody listens to
            // does nothing. It must never stop the character.
            _ => {}
        }
        self.ctx.report_event_for_state(layer_state_name, name);
        Ok(())
    }

    fn set_variable_bool(
        &mut self,
        reference: &AnimationVariableReference,
        value: bool,
    ) -> Result<(), String> {
        // ShoveAim/ShoveDefault.xml: FlagWhileAlive=ShoveAnim.
        if reference.name.eq_ignore_ascii_case("ShoveAnim") {
            if let Some(attack) = self.state.shove.as_mut() {
                attack.anim = value;
            }
            return Ok(());
        }
        if let Some(source) = &reference.sub_variable_source_name {
            self.set_grappled_variable(source, &reference.name, &value.to_string());
            return Ok(());
        }
        match reference.name.to_ascii_lowercase().as_str() {
            "isanimatingbackwards" => self.player.animating_backwards = value,
            "isdraggingcorpse" => self.state.grapple.dragging_flag = value,
            "grapplethrowoutwindow" => self.state.grapple.throw_out_window = value,
            "grapplethrowoverfence" => self.state.grapple.throw_over_fence = value,
            "grapplethrowintocontainer" => self.state.grapple.throw_into_container = value,
            // setBlockMovement
            "blockmovement" if self.state.ai == AiState::DraggingCorpse => {
                self.player.block_movement = value;
            }
            // setMoving
            "bmoving" if self.state.grapple.grappling => self.player.moving = value,
            _ => self.set_plain_variable(&reference.name, SlotValue::Bool(value)),
        }
        Ok(())
    }

    fn set_variable_float(&mut self, key: &str, value: f32) -> Result<(), String> {
        if key.eq_ignore_ascii_case("maxTwist") {
            self.state.max_twist = value;
            Ok(())
        } else {
            self.set_plain_variable(key, SlotValue::Float(value));
            Ok(())
        }
    }
}

/// Controller stages preserve the previous-animation-root -> world collision -> post-animation order.
/// On failure a caller must stop the frame; unsupported states are not replaced with a synthetic clip.
pub struct PlayerController {
    pub player: LocalPlayer,
    pub animator: AdvancedAnimator,
    pub animation_player: AnimationPlayer,
    clips: Rc<AnimationClips>,
    state: AnimState,
    frame_time: Option<PlayerFrameTime>,
    input_prepared: bool,
    globals: ZomboidGlobals,
    end_regen: i32,
    sandbox: SandboxOptions,
    climb_correction: Option<([f32; 2], [f32; 2])>,
    seat_steps: Option<[[f32; 2]; 3]>,
    live_body: LiveBody,
    body_step: BodyStep,
}

/// What the body does in the next tick.
#[derive(Default)]
enum BodyStep {
    /// nobody said: a step of the tick's own length, outdoors on a mild day
    #[default]
    Unset,
    /// the game's clock did not move
    Wait,
    Step(Box<BodyFacts>),
}

impl PlayerController {
    pub fn new(mut player: LocalPlayer, assets: &PlayerLocomotionAssets) -> Result<Self, String> {
        // AnimationClips::load_with_keyframes("Human") owns the source pose.
        // The renderer maps that pose by bone name into the selected body mesh's
        // target SkinningData; DesktopPlayer supplies FemaleBody.x for women.
        player.initialize_action_group(Rc::clone(&assets.action_group))?;
        let mut animator = AdvancedAnimator::init(
            Some(Rc::clone(&assets.animation_set)),
            Rc::clone(&assets.clips),
        );
        animator.motion_scale = assets.motion_scale;
        animator.rotation_scale = assets.rotation_scale;
        let root = player.action_context.get_current_state_name();
        let ai = ai_state_for(&root)?;
        if ai != AiState::Idle {
            return Err("player action graph initial state is not idle".into());
        }
        animator.set_state_names(&root, &[])?;
        // ModelManager.Add:500 -> ModelInstance.SetForceDir -> setTargetAndCurrentDirection.
        let mut animation_player = AnimationPlayer::default();
        // IsoGameCharacter.onAnimPlayerCreated and IsoPlayer.onAnimPlayerCreated:
        // bind the original Human counter-rotation, twist and reparent bones.
        animation_player.enable_player_pose_adjustments();
        let dir = player.base.forward_direction;
        animation_player.set_target_direction(dir.x, dir.y);
        animation_player.angle = animation_player.target_angle;
        animation_player.target_twist_angle = 0.0;
        animation_player.excess_twist = 0.0;
        player.aiming = false;
        player.on_floor = false;
        Ok(Self {
            player,
            animator,
            animation_player,
            clips: Rc::clone(&assets.clips),
            state: AnimState::default(),
            frame_time: None,
            input_prepared: false,
            globals: assets.globals.clone(),
            end_regen: assets.end_regen,
            sandbox: assets.sandbox.clone(),
            climb_correction: None,
            seat_steps: seat_steps(assets)?,
            live_body: LiveBody::new(assets.sandbox.clone(), assets.globals.clone()),
            body_step: BodyStep::Unset,
        })
    }

    /// Consume the root calculated by the previous postupdate; no dt multiplication.
    /// Scene mover should resolve the returned displacement exactly once and update
    /// player.current_square/position before finish_frame. Source input rates are sampled
    /// at the old square, before collision is committed.
    pub fn begin_frame(&mut self, time: PlayerFrameTime) -> Result<Vector2, String> {
        time.validate()?;
        if self.frame_time.is_some() {
            return Err("previous player frame has not finished".into());
        }
        if self.player.current_square.is_none() {
            return Err("player locomotion requires a resolved square".into());
        }
        self.climb_correction = None;
        self.player.preupdate();
        self.player
            .update_running_time(&mut self.animation_player, time.thirty_fps_multiplier);
        if self.state.last_collide_time > 0.0 {
            self.state.last_collide_time -= time.thirty_fps_multiplier;
        }
        if self.state.lunge_fall_timer > 0.0 {
            self.state.lunge_fall_timer -= time.thirty_fps_multiplier;
        }
        if self.state.grapple.grappling {
            // IsoGameCharacter.onDied, and IsoPlayer.updateInternal2 of a player who falls
            if self.player.is_dead() {
                self.state.grapple.let_go_of_grappled("GrapplerDied");
            } else if self.player.is_falling() {
                self.state.grapple.do_grapple = false;
                self.state.grapple.let_go_of_grappled("Aborted");
            }
        }
        self.player.grappling = self.state.grapple.grappling;
        let mut delta = if self.player.is_dead() || self.state.death_from_fall {
            self.player
                .consume_deferred_movement(&mut self.animation_player)
        } else {
            self.player
                .try_consume_deferred_movement(&mut self.animation_player)?
        };
        if self.player.grappling {
            // doDeferredMovement: getGrappleOffset
            delta.x += self.state.grapple.deferred_offset[0];
            delta.y += self.state.grapple.deferred_offset[1];
        }
        // IsoMovingObject.moveUnmodded sets the next coordinates; its current coordinates
        // remain unchanged until the caller's collision resolution.
        self.player.next_x += delta.x;
        self.player.next_y += delta.y;
        self.player.update_last_position();
        self.frame_time = Some(time);
        self.input_prepared = false;
        Ok(delta)
    }

    fn validate_input(
        &self,
        input: &LocalPlayerInput,
        rates: &MovementRateInputs,
    ) -> Result<(), String> {
        if self.player.is_dead() && !self.state.death_from_fall {
            // Local standing death graph only; unsupported traversal/grapple deaths remain explicit.
            if self.player.in_vehicle || self.player.has_path || self.player.asleep {
                return Err(not_ported(
                    "fatal injury outside local standing death graph",
                ));
            }
            return Ok(());
        }
        if input.gamepad
            || rates.foot_injury_update_required
            || !rates.bag_speed_modifiers.is_empty() || rates.equipped_no_sprint || rates.tutorial
            || (self.player.on_floor&&!self.state.ai.is_collision_reaction()&&!self.state.death_from_fall) || (self.player.is_dead()&&!self.state.death_from_fall)
            || (self.player.ignore_movement && !self.state.ai.ignores_movement()) || (self.player.block_movement&&!self.state.ai.is_collision_reaction()&&self.state.ai!=AiState::DraggingCorpse&&!self.death_drag_down_active()) || self.player.has_path
            || self.player.in_vehicle || (self.player.timed_action_active&&!self.hit_reaction_active())
            || self.player.auto_walk
            // IsoPlayer.updateInternal2: ignoreMovement returns before the
            // attack/context handlers. The public begin_tick entry points
            // validate the raw input before prepare_input consumes it.
            // Admit these keys only while the incoming/active hit reaction
            // owns input; prepare_input suppresses both before dispatch.
            || (!self.hit_reaction_active() && (input.attack_pressed || input.interact_pressed))
        {
            return Err(not_ported(
                "player controller outside unarmed standing keyboard/mouse locomotion",
            ));
        }
        if rates.in_trees_no_bush && !rates.in_trees
            || rates
                .tree_slow_factor
                .is_some_and(|v| !v.is_finite() || v <= 0.0 || !rates.in_trees_no_bush)
        {
            return Err("invalid original tree terrain facts".into());
        }
        self.player.inventory.current_carry_weight()?;
        if !input.move_vector.x.is_finite()
            || !input.move_vector.y.is_finite()
            || !input.aim_vector.x.is_finite()
            || !input.aim_vector.y.is_finite()
        {
            return Err("invalid player input vector".into());
        }
        Ok(())
    }

    fn prepare_input(
        &mut self,
        mut input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
        mut rand: Option<&mut RandAbstract<Random>>,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
        separate: impl FnOnce(
            &mut LocalPlayer,
            &mut AnimState,
            Option<&mut RandAbstract<Random>>,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.player.is_dead() && !self.state.death_from_fall {
            // IsoPlayer.OnDeath; its fade is the session's
            self.player.asleep = false;
            self.live_body.update_moodles_of_dead(&mut self.player)?;
            self.validate_input(&input, rates)?;
            self.stop_fatal_input();
            self.body_step = BodyStep::Wait;
            self.input_prepared = true;
            return Ok(());
        }
        self.update_ext(time.multiplier, rand.as_deref_mut());
        // IsoPlayer.updateMovementRates: aiming needs an empty BumpFallType
        input.aim_button &= self.state.bump_fall_type.is_empty();
        if self.player.asleep {
            // IsoPlayer.updateInternal2 returns before anything reads the other keys
            input = LocalPlayerInput {
                crouch_button: input.crouch_button,
                ..Default::default()
            };
        }
        let grapple = &self.state.grapple;
        let handling_body = grapple.picking_up_body || grapple.putting_down_body;
        if handling_body {
            // IsoPlayer.updateInternal2 and updateMovementFromInput
            input.aim_button = false;
            input.move_vector = Vector2::default();
        }
        if self.player.animating_backwards {
            // IsoPlayer.getInputMoveVector
            input.move_vector = Vector2::new(-input.move_vector.x, -input.move_vector.y);
        }
        let reacting = self.hit_reaction_active();
        if reacting {
            // The request may have arrived after the last action-context
            // update. Do not start another user action in that pending tick.
            // Active reactions still use the original deferred root motion.
            input.attack_pressed = false;
            input.interact_pressed = false;
            input.melee_pressed = false;
            self.state.melee_request = None;
            self.state.firearm_request = None;
            self.state.stomp_request = None;
            self.state.shove_candidate = None;
        }
        if self.state.ai == AiState::SitOnFurniture {
            // IsoGameCharacter.setIgnoreAimingInput
            input.aim_button = false;
        }
        if self.state.sit_on_ground || self.state.sit_on_furniture {
            // IsoGameCharacter.DoAttack: nobody attacks from the ground; the seated state drops the attack
            input.melee_pressed = false;
            self.state.melee_request = None;
            self.state.firearm_request = None;
            self.state.stomp_request = None;
            self.state.shove_candidate = None;
        }
        self.validate_input(&input, rates)?;
        // IsoGameCharacter.isInTrees2 explicitly excludes BumpedState.
        let mut suppressed_trees;
        let rates = if self.state.ai == AiState::Bumped {
            suppressed_trees = rates.clone();
            suppressed_trees.in_trees = false;
            suppressed_trees.in_trees_no_bush = false;
            suppressed_trees.tree_slow_factor = None;
            &suppressed_trees
        } else {
            rates
        };
        self.player.in_trees_no_bush = rates.in_trees_no_bush;
        self.player.tree_trip_pending = false;
        self.state.rope_penalty = rates.rope_zombie_penalty;
        // Ordinary Space shove, including the original upper-body shoveAim
        // while aiming/strafe.
        // IsoPlayer.updateInternal2: the melee key asks nothing of the gait; idle, movement, run, sprint, aim and strafe
        // all have a to_shove and a to_stomp
        let shove_requested = input.melee_pressed;
        let melee_requested = input.aim_button && !input.crouch_button;
        if self.state.melee_attack.is_some()
            || self.state.firearm_attack.is_some()
            || self.state.shove.is_some_and(|a| a.entered)
                && matches!(self.state.ai, AiState::Aim | AiState::Strafe)
        {
            // Keep the ordinary melee child's aim/strafe root alive through
            // its animation, but don't discard live mouse aim. The original
            // IsoPlayer.updateInternal2 samples getAimVector every update.
            // Retain the last heading only if the aim key has been released.
            if !input.aim_button || input.aim_vector.get_length_squared() == 0.0 {
                input.aim_vector = self.player.base.forward_direction;
            }
            input.aim_button = true;
            input.run_button = false;
            input.sprint_button = false;
            input.crouch_button = false;
        }
        if matches!(self.state.ai, AiState::Shove | AiState::Stomp) {
            input.move_vector = Vector2::default();
            input.aim_vector = Vector2::default();
            input.aim_button = false;
            input.run_button = false;
            input.sprint_button = false;
            input.crouch_button = false;
        }
        let active_climb = self.state.ai == AiState::ClimbFence;
        let pending_climb = (self.state.fence.is_some() && !active_climb)
            || (self.state.wall_climb.is_some() && self.state.ai != AiState::ClimbWall)
            || (self.state.rope.is_some() && !self.state.ai.is_rope());
        let active_window = self.state.ai.is_window();
        // ISBaseTimedAction defaults stopOnWalk/Run/Aim to true for these
        // window actions. Before entering the AI state, honour cancellation.
        if !active_window
            && self.state.window.is_some()
            && self
                .state
                .window
                .is_some_and(|w| !w.span.event_reported || w.aux.is_some())
            && (input.move_vector.get_length_squared() != 0.0 || input.aim_button)
        {
            self.state.window = None;
            self.state.rope = None;
            self.state.rope_exit = None;
        }
        let pending_window = self.state.window.is_some() && !active_window;
        if active_climb
            || active_window
            || reacting
            || self.state.ai.ignores_movement()
            || self.state.death_from_fall
            || self.player.asleep
        {
            // IsoPlayer.updateInternal2: sneak/near-wall precede the
            // ignoreMovement early return. Ordinary movement and player
            // endurance update do not run; the base stats stage still does.
            if self.player.asleep {
                self.player.player_moving = false;
            }
            self.player.pressed_movement = Some(input.move_vector.get_length_squared() != 0.0);
            self.player.update_sneak_key(input.crouch_button);
            self.player.near_wall_crouching = self.player.sneaking && rates.near_wall_crouching;
            if active_window || self.state.ai.is_collision_reaction() {
                self.player.pressed_run_button = Some(input.run_button);
            }
        } else {
            if pending_climb || pending_window {
                // This bounded adjacent zero-time action is stationary; no
                // pathfind or concurrent action is accepted by the request.
                input.move_vector = Vector2::default();
                input.aim_vector = Vector2::default();
                input.aim_button = false;
                input.run_button = false;
                input.sprint_button = false;
            }
            input.animation_ready = true;
            input.rendered_angle = Some(self.animation_player.get_rendered_angle());
            // IsoPlayer.getAimVector returns zero unless isAnyAimKeyDown,
            // even if forceAim independently makes isAiming true.
            if input.aim_button {
                input.aim_vector.normalize();
            } else {
                input.aim_vector.set(0.0, 0.0);
            }
            let globals = &self.globals;
            let end_regen = self.end_regen;
            let sit_on_ground = self.state.sit_on_ground || self.state.sit_on_furniture;
            let dragging_corpse = self.state.grapple.is_dragging_corpse();
            let severity = self
                .sandbox
                .get_int("InjurySeverity")
                .ok_or("missing InjurySeverity sandbox option")?;
            let state = &mut self.state;
            let mut separate = Some(separate);
            self.player.update_movement_input_with_hooks(
                input,
                rates,
                time.multiplier,
                time.thirty_fps_multiplier,
                time.real_seconds,
                matches!(state.ai, AiState::Bumped | AiState::DraggingCorpse),
                |player, stage| {
                    if stage == MovementStage::Separate {
                        if !pending_climb && !pending_window {
                            if let Some(separate) = separate.take() {
                                separate(player, state, rand.as_deref_mut())?;
                            }
                        }
                        return Ok(());
                    }
                    if let Some(facts) = rates.foot_injury {
                        if let Some(rand) = rand.as_deref_mut() {
                            player.update_foot_injuries(
                                facts,
                                time.thirty_fps_multiplier,
                                severity,
                                rand,
                            )?;
                        } else if facts.barefoot
                            && (facts.broken_glass || facts.terrain_modifier != 0)
                        {
                            return Err(not_ported(
                                "IsoPlayer.updateFootInjuries requires explicit RNG",
                            ));
                        }
                    }
                    Ok(())
                },
                |player| {
                    let facts = EnduranceInputs {
                        current_speed: player.current_speed,
                        running: player.is_running(),
                        sprinting: player.is_sprinting(),
                        player_moving: player.player_moving,
                        sneaking: player.sneaking,
                        dragging_corpse,
                        sitting: sit_on_ground,
                        resting: false,
                        in_vehicle: player.in_vehicle,
                        is_animal: false,
                        game_client: false,
                        game_server: false,
                        fitness_level: player.perk_level("Fitness"),
                        multiplier: time.multiplier,
                        running_endurance_reduce: globals.field("runningEnduranceReduce"),
                        sprinting_endurance_reduce: globals.field("sprintingEnduranceReduce"),
                        imobile_endurance_reduce: globals.field("imobileEnduranceReduce"),
                        sitting_endurance_multiplier: globals.sitting_endurance_multiplier,
                        end_regen,
                    };
                    update_endurance(
                        &mut player.stats,
                        &player.moodles,
                        &player.traits,
                        &player.nutrition,
                        facts,
                    )
                },
            )?;
            if self.player.tree_trip_pending && !self.player.is_falling() {
                self.request_tree_trip()?;
            }
            // pushed to another square while turning to it: IsoPlayer.climbOverFence and the window actions look at the
            // player's own square, find nothing to climb there and do nothing
            let at = self.player.current_square;
            self.state.fence.take_if(|f| at != Some(f.start));
            if self
                .state
                .window
                .take_if(|w| at != Some(w.span.start))
                .is_some()
            {
                self.state.rope = None;
                self.state.rope_exit = None;
            }
            if let Some(fence) = self.state.fence.as_mut() {
                self.player.base.set_forward_iso_direction(fence.dir)?;
                let dir = self.player.base.forward_direction;
                self.animation_player.set_target_direction(dir.x, dir.y);
                // ISClimbOverFence.waitToStart: faceDirection then shouldBeTurning.
                let twisting =
                    pz_math::rad_to_deg(self.animation_player.target_twist_angle).abs() > 1.0;
                let turning = pz_math::rad_to_deg(self.animation_player.excess_twist).abs() > 1.0
                    || (self.state.turning && twisting);
                if !turning && !fence.event_reported {
                    if let Some(thermo) = self.player.body_damage.thermoregulator.as_mut() {
                        thermo.set_metabolic_target(4.0); // Metabolics.JumpFence
                    }
                    self.player.action_context.report_event("EventClimbFence");
                    fence.event_reported = true;
                }
            }
            if let Some(w) = self.state.window.as_mut() {
                // faceThisObject's BarricadeAble branch faces N/W from the
                // object's square and S/E from its opposite; climb's Lua
                // faceDirection yields the same cardinal direction.
                if w.aux == Some(AdjacentAction::PickupFloorGlass) {
                    // IsoObject.getFacingPosition for unattached floor debris:
                    // actual square center, not the cardinal window-edge normal.
                    face_floor_glass(&mut self.player, w.span.end)?;
                } else {
                    w.face(&mut self.player)?;
                }
                let dir = self.player.base.forward_direction;
                self.animation_player.set_target_direction(dir.x, dir.y);
                let twisting =
                    pz_math::rad_to_deg(self.animation_player.target_twist_angle).abs() > 1.0;
                let turning = pz_math::rad_to_deg(self.animation_player.excess_twist).abs() > 1.0
                    || (self.state.turning && twisting);
                if let Some(aux) = w.aux {
                    if w.action_started || !turning {
                        if w.action_started {
                            w.action_progress += time.multiplier;
                        } else if matches!(
                            aux,
                            AdjacentAction::PickupFloorGlass
                                | AdjacentAction::Window(WindowAuxAction::RemoveGlass)
                        ) {
                            self.player.action_context.report_event("EventLootItem");
                        }
                        w.action_started = true;
                        w.span.event_reported = true;
                        if let (Some(t), Some(target)) = (
                            self.player.body_damage.thermoregulator.as_mut(),
                            aux.metabolic_target(),
                        ) {
                            t.set_metabolic_target(target);
                        }
                        if w.action_progress >= w.aux_duration {
                            w.operating = false;
                        }
                    }
                } else if !w.span.event_reported && (w.action_started || !turning) {
                    if w.action_started {
                        w.action_progress += time.multiplier;
                    }
                    w.action_started = true;
                    if w.kind == AiState::ClimbWindow {
                        if let Some(t) = self.player.body_damage.thermoregulator.as_mut() {
                            t.set_metabolic_target(4.0);
                        }
                    }
                    if w.kind == AiState::ClimbWindow
                        || w.kind == AiState::SmashWindow
                        || w.action_progress >= 1.0
                    {
                        self.player.action_context.report_event(match w.kind {
                            AiState::OpenWindow => "EventOpenWindow",
                            AiState::CloseWindow => "EventCloseWindow",
                            AiState::SmashWindow => "EventSmashWindow",
                            _ => "EventClimbWindow",
                        });
                        w.span.event_reported = true;
                    }
                }
            }
        }
        // IsoPlayer.updateInternal2 melee branch, after movement/endurance.
        if self.state.firearm_action.is_some()
            && (input.run_button
                || input.sprint_button
                || input.melee_pressed
                || self.player.sneaking)
        {
            self.state.firearm_action = None;
        }
        // ISLoadBulletsInMagazine/ISUnloadBulletsFromMagazine.updateLoadingTime:
        // one normalized cycle per second at ReloadSpeed. The asset drives the
        // actual contact at 50%, and its End event decides completion.
        if let Some(a) = self
            .state
            .firearm_action
            .as_mut()
            .filter(|a| a.magazine() && a.entered && !a.finishing)
        {
            if let Some(t) = self.player.body_damage.thermoregulator.as_mut() {
                t.set_metabolic_target(1.6);
            } // Metabolics.LightDomestic
            let previous = a.load_time;
            a.load_time = (previous + time.animation_delta * a.request.reload_speed) % 1.0;
            if previous > a.load_time {
                a.contacted = false;
            }
        }
        if let Some(request) = self.state.firearm_request.take() {
            if melee_requested
                && self.attack_ready()
                && self.state.ranged_weapon
                && matches!(self.state.equipment_weapon, "handgun" | "firearm")
            {
                if !request.single_shoot_speed.is_finite()
                    || request.single_shoot_speed <= 0.0
                    || !request.vertical_aim_angle.is_finite()
                    || !request.recoil_var_y.is_finite()
                {
                    return Err("invalid ranged animation facts".into());
                }
                self.state.firearm_aim_angle = request.vertical_aim_angle;
                self.state.attack_serial += 1;
                if !request.empty && !request.by_script {
                    self.state
                        .sound_cues
                        .push(super::player_sound_cues::SoundCue::Shoot);
                }
                self.state.firearm_attack = Some(FirearmAttack {
                    request,
                    initiate: true,
                    entered: false,
                    anim: false,
                    contacted: false,
                });
                self.player.charge_time = 0.0;
                self.player.use_charge_time = 0.0;
            }
        }
        // draggingBody-*: to_shove and to_stomp
        let dragging = self.state.ai == AiState::DraggingCorpse && !handling_body;
        if let Some(target) = self.state.stomp_request.take() {
            if input.melee_pressed
                && (dragging
                    || matches!(
                        self.state.ai,
                        AiState::Idle | AiState::Movement | AiState::Aim | AiState::Strafe
                    ))
                && self.state.stomp.is_none()
                && self.state.shove.is_none()
                && self.state.melee_attack.is_none()
                && self.state.firearm_attack.is_none()
                && self.state.firearm_action.is_none()
                && self.state.melee_delay <= 0.0
                && self.state.inventory_action.is_none()
                && self.state.window.is_none()
                && self.state.fence.is_none()
                && self.state.rope.is_none()
                && self.state.wall_climb.is_none()
                && !self.player.is_falling()
            {
                self.state.attack_serial += 1;
                self.state.stomp = Some(StompAttack {
                    target,
                    initiate: true,
                    entered: false,
                    anim: false,
                    attacked: false,
                });
            }
        }
        if shove_requested && self.state.stomp.is_none() && self.state.melee_attack.is_none()
            && (dragging || matches!(self.state.ai,AiState::Idle|AiState::Movement|AiState::Aim|AiState::Strafe)) && self.state.shove.is_none()
            && self.state.melee_delay<=0.0 && self.state.inventory_action.is_none() && self.state.firearm_attack.is_none() && self.state.firearm_action.is_none()
            && self.state.fence.is_none() && self.state.wall_climb.is_none()
            && self.state.rope.is_none() && self.state.window.is_none()
            && !self.player.is_falling() && !self.state.ranged_weapon
            // On the first aim tick, let the root enter Aim/Strafe before
            // submitting a child attack (idle has no shove child).
            && (dragging || (self.player.aiming&&matches!(self.state.ai,AiState::Aim|AiState::Strafe)) || (!self.player.aiming&&matches!(self.state.ai,AiState::Idle|AiState::Movement)))
        {
            let rng = rand.as_deref_mut().ok_or("shove requires original RNG")?;
            // CombatManager.pressedAttack: UNARMED possibleAttack weighted
            // draw, combat-speed draw (Bob_Shove has literal speed .8),
            // attack variation, then target-dependent critical chance.
            let _ = rng.next_long(10);
            let _ = rng.next_float(1.1, 1.2);
            match rng.next(3) {
                0 => {
                    let _ = rng.next_float(-1.0, -0.5);
                }
                2 => {
                    let _ = rng.next_float(0.5, 1.0);
                }
                _ => {}
            }
            let critical = self.state.shove_candidate.is_some_and(|target| {
                let m = &self.player.moodles;
                let chance = super::player_combat::shove_critical_chance(
                    self.player.perk_level("Strength"),
                    m.get_moodle_level(MoodleType::Endurance),
                    m.get_moodle_level(MoodleType::HeavyLoad),
                    m.get_moodle_level(MoodleType::Panic),
                    target.from_behind,
                    target.target_has_target,
                );
                (rng.next(100) as f32) < chance
            });
            self.state.attack_serial += 1;
            self.state.shove = Some(ShoveAttack {
                initiate: true,
                entered: false,
                attacked: false,
                critical,
                anim: false,
                slowing: false,
            });
            self.player.charge_time = 0.0;
            self.player.use_charge_time = 0.0;
        }
        self.state.shove_candidate = None;
        // CombatManager.pressedAttack, ordinary standing aimed blunt swing.
        // WeaponType.ONE_HANDED/TWO_HANDED weighted attack list: 20/10/10.
        if let Some(request) = self.state.melee_request.take() {
            if melee_requested
                && self.attack_ready()
                && self.state.melee_delay <= 0.0
                && matches!(
                    self.state.equipment_weapon,
                    "1handed" | "2handed" | "knife" | "heavy" | "spear" | "chainsaw"
                )
            {
                let rng = rand.as_deref_mut().ok_or("melee requires original RNG")?;
                // WeaponType.getPossibleAttack: heavy has no uppercut, a spear and a chainsaw have the one attack
                let total = match self.state.equipment_weapon {
                    "heavy" => 30,
                    "spear" | "chainsaw" => 10,
                    _ => 40,
                };
                let mut attack_type = match rng.next_long(total) {
                    0..=19 => "default",
                    20..=29 => "overhead",
                    _ => "uppercut",
                };
                let m = &self.player.moodles;
                let mut speed = 0.8 * request.base_speed;
                speed -= m.get_moodle_level(MoodleType::Endurance) as f32 * 0.07;
                speed -= m.get_moodle_level(MoodleType::HeavyLoad) as f32 * 0.07;
                speed += request.skill as f32 * 0.03;
                speed += self.player.perk_level("Fitness") as f32 * 0.02;
                speed *= rng.next_float(1.1, 1.2);
                speed = (speed * request.speed_multiplier).clamp(0.8, 1.6);
                if self.state.equipment_weapon == "heavy" {
                    speed *= 1.2;
                }
                let variation = match rng.next(3) {
                    0 => rng.next_float(-1.0, -0.5),
                    2 => rng.next_float(0.5, 1.0),
                    _ => 0.0,
                };
                // CombatManager.pressedAttack clears criticalHit on ordinary
                // knife attacks unless the separate close-kill branch was selected.
                let critical = if let Some(chance) = request.critical_chance {
                    if request.overhead {
                        attack_type = "overhead";
                    }
                    let rolled = (rng.next(100) as f32) < chance;
                    rolled && self.state.equipment_weapon != "knife"
                } else {
                    if request.floor_target.is_none() {
                        attack_type = "miss";
                    }
                    false
                };
                // CombatManager.pressedAttack adds 10% after the normal
                // calculateCombatSpeed clamp, only for a critical hit.
                if critical {
                    speed *= 1.1;
                }
                self.state.attack_serial += 1;
                self.state.melee_attack = Some(MeleeAttack {
                    request,
                    initiate: true,
                    anim: false,
                    attacked: false,
                    entered: false,
                    critical,
                    attack_type,
                    variation,
                    speed,
                    slowing: false,
                    reaction: "",
                });
                // IsoPlayer.updateInternal2 consumes the accumulated charge
                // on an attempted attack; subsequent swings must recharge.
                self.player.charge_time = 0.0;
                self.player.use_charge_time = 0.0;
            }
        }
        // IsoGameCharacter.updateInternal decrements meleeDelay after player input.
        self.state.melee_delay = (self.state.melee_delay - 0.625 * time.multiplier).max(0.0);
        // IsoGameCharacter.updateInternal: updateFalling occurs after
        // IsoPlayer.updateInternal2, before moodles, health and awake stats.
        if let Some(floor) = rates.fall_floor {
            self.state.height_above_floor = floor.height_above_floor;
            let should_fall = !matches!(self.state.ai, AiState::ClimbFence | AiState::ClimbWindow)
                && !self.state.rope.is_some_and(|r| r.climbing);
            let step = update_falling(
                self.player.base.moving.z,
                self.player.last_fall_speed,
                floor.height_above_floor,
                time.animation_delta,
                should_fall,
            )?;
            self.player.base.moving.z = step.z;
            self.player.last_fall_speed = step.speed;
            self.player.fall_time = step.fall_time;
            self.player.falling = step.falling;
            self.player.fall_min_z = floor.min_floor_z;
            self.player.is_on_ground = step.on_ground;
            if let Some(speed) = step.impact {
                let fall = FallDamage::from_speed(speed);
                if fall.is_fall() {
                    self.state.fall_damage = fall;
                    let severity = self
                        .sandbox
                        .get_int("InjurySeverity")
                        .ok_or("missing InjurySeverity sandbox option")?;
                    let bone_fracture = match self.sandbox.get("BoneFracture") {
                        Some(crate::zombie::sandbox_options::Value::Boolean(v)) => *v,
                        _ => return Err("missing BoneFracture sandbox option".into()),
                    };
                    let inputs = LandingInputs {
                        natural_floor: floor.natural_floor,
                        capacity_weight: self.player.inventory.current_carry_weight()?,
                        max_weight: self.player.max_weight as f32,
                        injury_severity: severity,
                        bone_fracture,
                    };
                    let rng = rand.as_deref_mut().ok_or("landing requires original RNG")?;
                    let result =
                        apply_landing_impact(&mut self.player, fall, inputs, rng, |player, _| {
                            // The existing controlled body stage projects health
                            // and pain. Full BodyDamage.Update and its RNG remain
                            // unported, including later wound progression.
                            player.body_damage.refresh_local_injury_health();
                            player.body_damage.refresh_local_injury_pain(
                                &mut player.stats,
                                severity,
                                time.multiplier,
                            );
                            Ok(())
                        })?;
                    // IsoPlayer.handleLandingImpact and playPainVoicesFromFallDamage (whose low voice's name starts
                    // with a space, so no sound has it), then BodyPart.generateFracture
                    let cues = &mut self.state.sound_cues;
                    if fall.is_fall() {
                        cues.push(super::player_sound_cues::SoundCue::StopVoice(
                            "DeathFall".into(),
                        ));
                    }
                    if result.pain_voice {
                        cues.voice_always(if fall.is_more_than_light() {
                            "PainFromFallHigh"
                        } else {
                            " PainFromFallLow"
                        });
                    }
                    if result
                        .injuries
                        .iter()
                        .any(|i| i.kind == super::player_landing::LandingInjuryKind::Fracture)
                    {
                        cues.play("FirstAidFracture");
                    }
                    self.state.death_from_fall |= result.killed_by_fall;
                    let spilled = result.blood_splats.iter().copied();
                    self.live_body().spill_floor_blood(spilled);
                    self.state.last_landing = Some((fall, result));
                }
            }
            if !should_fall {
                self.state.fall_damage.reset();
            }
        }
        if self.state.death_from_fall {
            // The landing/dead animation graph continues. Do not run living
            // needs, inventory actions or corpse/reanimation simulation.
            self.input_prepared = true;
            return Ok(());
        }
        // IsoPlayer.updateInternal2 -> IsoGameCharacter.updateInternal
        self.update_body(time, rand.as_deref_mut(), auto_drink)?;
        if self.player.is_dead() {
            self.stop_fatal_input();
            self.input_prepared = true;
            return Ok(());
        }
        self.state
            .update_momentum(&self.player, time.animation_delta);
        // OpenWindowState/CloseWindowState.execute is in StateMachine.update,
        // after the base stats stage. Raw movement cancels, not a synthetic
        // completion or a scene toggle.
        if active_window && self.state.ai != AiState::ClimbWindow {
            let w = self.state.window.as_mut().ok_or("missing window params")?;
            if input.move_vector.get_length_squared() != 0.0 || !w.target_present {
                w.operating = false;
            }
            if w.operating {
                w.face(&mut self.player)?;
            }
            if w.kind == AiState::SmashWindow {
                if let Some(t) = self.player.body_damage.thermoregulator.as_mut() {
                    t.set_metabolic_target(2.5);
                }
            }
        }
        if self.state.ai.is_rope() {
            let factor = match self.sandbox.get("MuscleStrainFactor") {
                Some(crate::zombie::sandbox_options::Value::Double(v)) => *v,
                _ => return Err("missing MuscleStrainFactor".into()),
            };
            let facts = self.rope_inputs()?;
            let floor = rates
                .fall_floor
                .ok_or("rope requires resident floor facts")?;
            let step = self
                .state
                .rope
                .as_mut()
                .ok_or("missing active rope")?
                .execute(
                    &mut self.player,
                    time.multiplier,
                    &mut self.state.rope_time,
                    facts,
                    rates.rope_here,
                    floor.min_floor_z,
                    factor,
                    rand.as_deref_mut().ok_or("rope requires original RNG")?,
                )?;
            if let RopeStep::FinishedUp(exit) = step {
                let (start, end) = self.state.rope_exit.ok_or("missing validated rope exit")?;
                match exit {
                    RopeExit::Fence => {
                        let mut f = LowFenceClimb::new(start, end)?;
                        f.event_reported = true;
                        self.state.fence = Some(f);
                        self.player.action_context.report_event("EventClimbFence");
                    }
                    RopeExit::OpenWindow => {
                        let mut w = WindowAction::new(start, end, AiState::ClimbWindow)?;
                        w.span.event_reported = true;
                        self.state.window = Some(w);
                        self.player.action_context.report_event("EventClimbWindow");
                    }
                    _ => return Err("unsupported rope exit".into()),
                }
            }
        }
        if self.state.ai == AiState::ClimbWall {
            let factor = match self.sandbox.get("MuscleStrainFactor") {
                Some(crate::zombie::sandbox_options::Value::Double(v)) => *v,
                _ => return Err("missing MuscleStrainFactor".into()),
            };
            let wall = self
                .state
                .wall_climb
                .as_mut()
                .ok_or("missing wall climb params")?;
            let correction = wall.execute(
                &mut self.player,
                time.multiplier,
                time.thirty_fps_multiplier,
                factor,
            )?;
            // The original ClimbOverWallState.execute calls setX/setY only
            // before the ClimbFenceStarted animation event. After that, the
            // success/fail animation's root may carry the player beyond the
            // adjacent landing square. It is ordinary movement, not a new
            // alignment correction constrained to the wall's two squares.
            if !wall.started {
                self.climb_correction = Some(correction);
            }
        }
        if active_climb {
            self.climb_correction = Some(
                self.state
                    .fence
                    .ok_or("missing active fence params")?
                    .execute(&mut self.player, time.thirty_fps_multiplier)?,
            );
        }
        if self.state.ai == AiState::Bumped {
            self.player.block_movement = self.state.bump_fall || self.state.bump_staggered;
        }
        if self.state.ai == AiState::CollideWall {
            self.state.last_collide_time = 70.0;
        }
        if matches!(self.state.ai, AiState::KnockedDown | AiState::OnGround) {
            self.state.reanimate_timer -= time.thirty_fps_multiplier;
        }
        if self.state.ai == AiState::SitOnGround {
            self.state
                .sit_on_ground(self.player.pressed_movement == Some(true));
        }
        if self.state.ai == AiState::SitOnFurniture {
            self.state
                .sit_furniture(self.player.pressed_movement == Some(true));
        }
        if self.state.ai == AiState::Fishing
            && self.state.sit_on_ground
            && self.player.pressed_movement == Some(true)
        {
            // FishingState.execute
            self.state.stop_actions = true;
            let on = Some(SlotValue::Bool(true));
            self.state.set_shared("forcegetup", on);
        }
        if self.state.ai == AiState::ClimbWindow {
            self.climb_correction = Some(
                self.state
                    .window
                    .as_mut()
                    .ok_or("missing climb window params")?
                    .execute_climb(
                        &mut self.player,
                        time.thirty_fps_multiplier,
                        &self.state.climb_zombies,
                        rand,
                    )?,
            );
        }
        self.input_prepared = true;
        Ok(())
    }

    /// Preferred source-order entry: preupdate -> previous root -> local input and momentum.
    /// Caller applies the returned root to its persistent scene mover, then updates the
    /// player's resolved position and calls finish_tick. Standing endurance and its moodle
    /// and carried-weight moodle are updated, followed by awake needs. Other body lifecycle stages remain out of scope.
    pub fn begin_tick(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
    ) -> Result<Vector2, String> {
        self.begin_tick_with_auto_drink(input, rates, time, |_| Ok(()))
    }

    /// IsoGameCharacter.updateThirst invokes autoDrink before awake needs.
    /// The desktop provides live inventory scripts at this exact stage.
    pub fn begin_tick_with_auto_drink(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
    ) -> Result<Vector2, String> {
        self.validate_input(&input, rates)?;
        let root = self.begin_frame(time)?;
        self.prepare_input(input, rates, time, None, auto_drink, |_, _, _| Ok(()))?;
        Ok(root)
    }

    /// The live local input path: original foot injuries use the same RNG as
    /// postupdate animation, at updateMovementRates before scene collision.
    pub fn begin_tick_with_rng_and_auto_drink(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
        rand: &mut RandAbstract<Random>,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
    ) -> Result<Vector2, String> {
        self.validate_input(&input, rates)?;
        let root = self.begin_frame(time)?;
        self.prepare_input(input, rates, time, Some(rand), auto_drink, |_, _, _| Ok(()))?;
        Ok(root)
    }

    /// Live local movement with the scene's actual ordered character
    /// separation at IsoPlayer.updateInternal2's separate() call site.
    /// The callback returns the corrected root and only admitted overlaps.
    /// No callback during ignoreMovement or pending portal actions.
    /// The returned root already includes separation; do not separate again.
    pub fn begin_tick_with_contacts(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
        rand: &mut RandAbstract<Random>,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
        separate: impl FnOnce(&LocalPlayer, Vector2) -> Result<(Vector2, Vec<CharacterContact>), String>,
    ) -> Result<(Vector2, Vec<CharacterBump>), String> {
        self.validate_input(&input, rates)?;
        let mut root = self.begin_frame(time)?;
        let mut bumps = Vec::new();
        self.prepare_input(
            input,
            rates,
            time,
            Some(rand),
            auto_drink,
            |player, state, rand| {
                let (corrected, contacts) = separate(player, root)?;
                if !corrected.x.is_finite() || !corrected.y.is_finite() {
                    return Err("non-finite separated root".into());
                }
                root = corrected;
                player.next_x = player.base.moving.x + root.x;
                player.next_y = player.base.moving.y + root.y;
                let rand = rand.ok_or("separate requires explicit RNG")?;
                for mut contact in contacts {
                    // Subsequent contacts of the same separate() call observe
                    // the lastBump timestamp assigned by an earlier contact.
                    contact.recent_bump |= !bumps.is_empty();
                    if let Some(bump) =
                        Self::apply_character_contact_at_stage(state, player, contact, rand)?
                    {
                        bumps.push(bump);
                    }
                }
                Ok(())
            },
        )?;
        Ok((root, bumps))
    }

    /// Postupdate after the scene has resolved collision. in_room is getRoom()!=null on
    /// the *resolved* square, not the pre-move terrain or a negated outside flag.
    pub fn finish_tick(
        &mut self,
        time: PlayerFrameTime,
        in_room: bool,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let severity = self
            .sandbox
            .get_int("InjurySeverity")
            .ok_or("missing InjurySeverity sandbox option")?;
        self.finish_tick_with_fall_effect(time, in_room, rand, |p, r| {
            super::player_collision::fallen_on_knees(p, r, severity)
        })
    }

    /// The world around the body for the next tick, on the game's clock; None: the clock did not move since the last one.
    pub fn set_body_facts(&mut self, facts: Option<BodyFacts>) {
        self.body_step = facts.map_or(BodyStep::Wait, |f| BodyStep::Step(Box::new(f)));
    }

    pub fn live_body(&mut self) -> &mut LiveBody {
        &mut self.live_body
    }

    /// The body's part of the update: `LiveBody::tick`. Without the caller's RNG the body draws from its own.
    fn update_body(
        &mut self,
        time: PlayerFrameTime,
        rand: Option<&mut RandAbstract<Random>>,
        auto_drink: impl FnOnce(&mut LocalPlayer) -> Result<(), String>,
    ) -> Result<(), String> {
        let facts = match std::mem::replace(&mut self.body_step, BodyStep::Unset) {
            BodyStep::Wait => return auto_drink(&mut self.player),
            BodyStep::Step(facts) => *facts,
            BodyStep::Unset => {
                let mut mild = ClimateManager::default();
                mild.climate_floats[FLOAT_TEMPERATURE].final_value = 22.0;
                let game_time = GameTime {
                    minutes_per_day: 30.0 / time.delta_minutes_per_day,
                    fps_multiplier: time.multiplier / 0.8,
                    ..Default::default()
                };
                BodyFacts::outdoors(game_time, 1.0 / time.real_seconds, Rc::new(mild))
            }
        };
        let ai = self.state.ai;
        let melee = self.state.melee_attack.as_ref();
        let activity = BodyActivity {
            attacking: melee
                .is_some_and(|a| !a.attack_type.is_empty())
                .then_some(self.state.equipment_weapon),
            fitness_exercise: ai == AiState::Fitness,
            in_swipe_state: melee.is_some(),
            in_swipe_or_climb_state: melee.is_some()
                || matches!(
                    ai,
                    AiState::ClimbFence | AiState::ClimbWindow | AiState::Shove | AiState::Stomp
                ),
            sitting: ai == AiState::SitOnGround || self.state.sit_on_furniture,
        };
        let mut own = None;
        let rand = match rand {
            Some(r) => r,
            None => own.insert(self.live_body.body.world.rand.clone()),
        };
        let done = self
            .live_body
            .tick(&mut self.player, facts, activity, rand, auto_drink);
        if let Some(r) = own {
            self.live_body.body.world.rand = r;
        }
        done
    }

    /// BumpedState.exit calls fallenOnKnees synchronously before clearing the
    /// reaction and entering getup. The live body's owner supplies the actual
    /// injury/visual implementation and uses the shared original RNG.
    pub fn finish_tick_with_fall_effect(
        &mut self,
        time: PlayerFrameTime,
        in_room: bool,
        rand: &mut RandAbstract<Random>,
        mut fallen_on_knees: impl FnMut(
            &mut LocalPlayer,
            &mut RandAbstract<Random>,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.frame_time != Some(time) || !self.input_prepared {
            return Err("player finish_tick requires the matching prepared frame".into());
        }
        if self.player.current_square.is_none() {
            return Err("player postupdate has no resolved square".into());
        }
        self.state.indoors = in_room;
        let severity = self
            .sandbox
            .get_int("InjurySeverity")
            .ok_or("missing InjurySeverity sandbox option")?;
        if let Some(w) = self.state.window.as_mut() {
            if w.kind == AiState::ClimbWindow && w.span.event_reported && !w.scratch_rolled {
                w.scratch_rolled = true;
                w.scratch_pending =
                    climb_window_scratches(w.glass_remaining, |bound| rand.next(bound));
            }
            if self.state.ai == AiState::ClimbWindow && w.span.started && w.scratch_pending {
                w.scratch_pending = false;
                self.state.sound_cues.voice_always("PainFromGlassCut");
                let fast = self.player.has_trait("FastHealer");
                let slow = self.player.has_trait("SlowHealer");
                self.player
                    .body_damage
                    .set_scratched_window(rand, fast, slow, severity)?;
            }
            if let Some(aux) = w.aux {
                if w.action_started && !w.aux_sound_started {
                    w.aux_sound_started = true;
                    // start() of the action's Lua (the hammering comes from the animation events)
                    let cues = &mut self.state.sound_cues;
                    match aux {
                        AdjacentAction::Window(WindowAuxAction::AddSheet) => {
                            cues.play("CurtainSheetAdd")
                        }
                        AdjacentAction::Window(WindowAuxAction::RemoveSheet) => {
                            cues.play("CurtainSheetRemove")
                        }
                        AdjacentAction::Window(WindowAuxAction::Unbarricade {
                            crowbar, ..
                        }) => cues.action(Some(if crowbar {
                            "BeginRemoveBarricadePlankCrowbar"
                        } else {
                            "BeginRemoveBarricadePlank"
                        })),
                        AdjacentAction::Window(WindowAuxAction::MetalWork { remove, .. }) => cues
                            .action(Some(if remove {
                                "BeginRemoveBarricadeMetal"
                            } else {
                                "BlowTorch"
                            })),
                        AdjacentAction::Window(WindowAuxAction::Barricade { .. }) => {}
                        AdjacentAction::Window(WindowAuxAction::RemoveGlass)
                        | AdjacentAction::PickupFloorGlass => {
                            cues.push(super::player_sound_cues::SoundCue::Square {
                                file: "RemoveBrokenGlass".into(),
                                at: w.span.start,
                            })
                        }
                    }
                    if matches!(
                        aux,
                        AdjacentAction::Window(
                            WindowAuxAction::AddSheet
                                | WindowAuxAction::RemoveSheet
                                | WindowAuxAction::Unbarricade { .. }
                        )
                    ) {
                        // Lua starts these through IsoGameCharacter.playSound / DummyCharacterSoundEmitter.
                        let _ = rand.next(i32::MAX);
                    }
                }
                if !w.operating {
                    match aux {
                        AdjacentAction::Window(action) => {
                            // perform()
                            self.state.sound_cues.action(None);
                            match action {
                                WindowAuxAction::Unbarricade { .. } => {
                                    self.state.sound_cues.play("RemoveBarricadePlank")
                                }
                                WindowAuxAction::MetalWork { remove, .. } => {
                                    self.state.sound_cues.play(if remove {
                                        "RemoveBarricadeMetal"
                                    } else {
                                        "AddBarricadeMetal"
                                    })
                                }
                                _ => {}
                            }
                            if matches!(action, WindowAuxAction::Unbarricade { .. }) {
                                let _ = rand.next(i32::MAX);
                            }
                            self.state.window_mutation =
                                Some((w.span.start, w.span.end, action.mutation()));
                        }
                        AdjacentAction::PickupFloorGlass => {
                            self.state.floor_glass_pickup = Some((w.span.start, w.span.end));
                        }
                    }
                    self.state.window = None;
                }
            }
        }
        // stop() of a cancelled action
        if self.state.window.is_none() {
            self.state.sound_cues.action(None);
        }
        if let Err(error) =
            self.post_update_animation(time.animation_delta, rand, &mut fallen_on_knees)
        {
            let root = self.player.action_context.get_current_state_name();
            let children = self.player.action_context.get_child_state_names();
            let tracks = self.animator.tracks().iter().map(|t| format!(
                "{}[layer={},weight={},mask_unported={},ragdoll={},grappler={},matching_grappled={:?},deferred_rotation={},deferred_bone={:?},finished={}]",
                t.name, t.layer_depth, t.get_blend_weight(), t.bone_mask_unported,
                t.is_ragdoll(), t.is_grappler(), t.matching_grappled_anim_node,
                t.use_deferred_rotation, t.deferred_bone, t.is_finished(),
            )).collect::<Vec<_>>().join(", ");
            return Err(format!(
                "player postupdate root={root} children={children:?} tracks={tracks}: {error}"
            ));
        }
        self.frame_time = None;
        self.input_prepared = false;
        Ok(())
    }

    /// Compatibility entry when the caller has already resolved the scene movement between
    /// begin_frame and finish_frame; all input facts must come from the pre-collision state.
    /// Prefer begin_tick/finish_tick so local input executes before collision as in Java.
    pub fn finish_frame(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        time: PlayerFrameTime,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        if self.state.fence.is_some() || self.state.window.is_some() || self.state.rope.is_some() {
            return Err("portal action requires begin_tick before scene collision".into());
        }
        if self.frame_time != Some(time) || self.input_prepared {
            return Err("player finish_frame requires the matching begin_frame".into());
        }
        self.prepare_input(input, rates, time, Some(rand), |_| Ok(()), |_, _, _| Ok(()))?;
        self.finish_tick(time, rates.in_room, rand)
    }

    /// IsoGameCharacter.postUpdateAnimating, the visual AnimationPlayer.Update branch.
    fn post_update_animation(
        &mut self,
        dt: f32,
        rand: &mut RandAbstract<Random>,
        fallen_on_knees: &mut impl FnMut(
            &mut LocalPlayer,
            &mut RandAbstract<Random>,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut ctx = std::mem::take(&mut self.player.action_context);
        let result = self.post_update_animation_inner(dt, rand, &mut ctx, fallen_on_knees);
        self.player.action_context = ctx;
        result
    }

    fn post_update_animation_inner(
        &mut self,
        dt: f32,
        rand: &mut RandAbstract<Random>,
        ctx: &mut ActionContext,
        fallen_on_knees: &mut impl FnMut(
            &mut LocalPlayer,
            &mut RandAbstract<Random>,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        let dir = self.player.base.forward_direction;
        // IsoPlayer.allowsTwist and getShoulderTwistWeight: aim takes
        // precedence over sneak; even stationary aiming allows twist.
        self.animation_player.set_target_direction(dir.x, dir.y);
        let allows_twist = self.allows_twist();
        let shoulder_weight = if self.player.aiming {
            1.0
        } else if self.player.sneaking {
            0.6
        } else {
            0.75
        };
        self.animation_player
            .update_forward_direction(dir, allows_twist, shoulder_weight);
        self.state
            .update_turning(&self.player, &self.animation_player, ctx);
        if ctx.update(&View {
            player: &self.player,
            state: &self.state,
        }) {
            let root = ctx.get_current_state_name();
            let children = ctx.get_child_state_names();
            let ai = ai_state_for(&root)?;
            if ai == AiState::Stomp && self.state.stomp.is_none() {
                return Err("stomp entered without attack request".into());
            }
            if ai == AiState::Shove && self.state.shove.is_none() {
                return Err("shove entered without attack request".into());
            }
            if ai == AiState::ClimbFence && !self.state.fence.is_some_and(|f| f.event_reported) {
                return Err("climbFence entered without a validated low-fence request".into());
            }
            if ai.is_rope() && self.state.rope.is_none() {
                return Err("rope without validated request".into());
            }
            if ai == AiState::ClimbWall && self.state.wall_climb.is_none() {
                return Err("climbwall without validated request".into());
            }
            if ai.is_window()
                && !self
                    .state
                    .window
                    .is_some_and(|w| w.kind == ai && w.span.event_reported)
            {
                return Err("window state entered without validated request".into());
            }
            if ai == AiState::Bumped && self.state.bump_side.is_none() {
                return Err("bumped entered without character/obstacle contact".into());
            }
            if ai == AiState::CollideWall && !self.state.collide_wall {
                return Err("collide entered without validated wall contact".into());
            }
            if ai == AiState::GetUp
                && !matches!(
                    self.state.ai,
                    AiState::Bumped
                        | AiState::CollideWall
                        | AiState::GetUp
                        | AiState::KnockedDown
                        | AiState::OnGround
                        | AiState::ClimbFence
                        | AiState::SitOnGround
                        | AiState::SitOnFurniture
                        | AiState::Fishing
                )
            {
                return Err(not_ported("getup outside collision reaction"));
            }
            if ai == AiState::Falling && !self.player.is_falling() {
                return Err("falling without vertical fall".into());
            }
            if ai == AiState::KnockedDown && !self.state.knocked_down {
                return Err("knockeddown without landing event".into());
            }
            if ai == AiState::FallDown && !self.player.is_dead() {
                return Err(not_ported("nonfatal ordinary falldown"));
            }
            if ai == AiState::OnGround && !self.state.death_from_fall && !self.player.is_dead() {
                return Err(not_ported("living on-ground outside height fall"));
            }
            // IsoPlayer.initializeStates registers no AI state for these turning child states;
            // the original StateMachine receives null child slots. The AnimLayer itself owns
            // their timing/masks/deferred rotation. aim-strafe maps to the
            // root Strafe singleton and does not enter a second AI state.
            if children.iter().any(|s| {
                !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "turning"
                        | "turning180"
                        | "turningidle180"
                        | "turningmovement180"
                        | "turningaim180"
                        | "aim-strafe"
                        | "actions"
                        | "melee"
                        | "ranged"
                        | "shoveaim"
                        | "emote"
                        | "ext"
                        | "sitext"
                        | "shove"
                        | "shovewithfirearm"
                        | "shovewithhandgun"
                        | "stomp"
                        | "hitreactionpvp"
                        | "hitreaction-hit"
                )
            }) {
                return Err(not_ported(&format!(
                    "player animation sublayers {children:?}"
                )));
            }
            let root_or_child = |name: &str| {
                root.eq_ignore_ascii_case(name)
                    || children.iter().any(|s| s.eq_ignore_ascii_case(name))
            };
            let melee_child = root_or_child("melee");
            let ranged_child = root_or_child("ranged");
            if ranged_child {
                let a = self
                    .state
                    .firearm_attack
                    .as_mut()
                    .ok_or("ranged child without validated attack")?;
                a.entered = true;
                a.initiate = false;
            } else if self.state.firearm_attack.is_some_and(|a| a.entered) {
                self.state.firearm_attack = None;
            }
            if let Some(a) = self.state.firearm_action.as_mut() {
                if children.iter().any(|s| s.eq_ignore_ascii_case("actions")) {
                    a.entered = true;
                } else if a.entered {
                    self.state.firearm_action = None;
                }
            }
            if melee_child {
                let a = self
                    .state
                    .melee_attack
                    .as_mut()
                    .ok_or("melee child without validated attack")?;
                a.entered = true;
                a.initiate = false;
            } else if self.state.melee_attack.is_some_and(|a| a.entered) {
                self.state.melee_attack = None;
            }
            // PlayerEmoteState, a sub-state of standing and walking
            let emote_child = children.iter().any(|s| s.eq_ignore_ascii_case("emote"));
            if emote_child != self.state.emote {
                self.state.emote = emote_child;
                if emote_child {
                    let on = Some(SlotValue::Bool(true));
                    self.state.set_shared("emoteplaying", on);
                } else {
                    self.state.set_shared("emoteplaying", None);
                    self.state.set_shared("emote", None);
                }
            }
            // PlayerExtState, a sub-state of standing and sitting
            let ext_child = children
                .iter()
                .any(|s| s.eq_ignore_ascii_case("ext") || s.eq_ignore_ascii_case("sitext"));
            if ext_child != self.state.ext {
                self.state.ext = ext_child;
                self.state.ext_serial += u32::from(ext_child);
                let playing = ext_child.then_some(SlotValue::Bool(true));
                self.state.set_shared("extplaying", playing);
            }
            let shove_child =
                children.iter().any(|s| is_shove_state(s)) || root.eq_ignore_ascii_case("shoveAim");
            if shove_child {
                let a = self
                    .state
                    .shove
                    .as_mut()
                    .ok_or("shove child without validated attack")?;
                if !a.entered {
                    // SwipeStatePlayer.enter
                    self.state.sound_cues.play("AttackShove");
                    let _ = rand.next_long(i64::MAX);
                }
                a.entered = true;
                a.initiate = false;
            } else if self.state.ai != AiState::Shove
                && ai != AiState::Shove
                && self.state.shove.is_some_and(|a| a.entered)
            {
                self.state.shove = None;
            }
            // from walking or strafing the stomp is a sub-state
            if children.iter().any(|s| s.eq_ignore_ascii_case("stomp")) {
                let a = (self.state.stomp.as_mut()).ok_or("stomp child without attack request")?;
                if !a.entered {
                    self.state.sound_cues.play("AttackStomp");
                }
                a.entered = true;
                a.initiate = false;
            } else if ai != AiState::Stomp && self.state.stomp.is_some_and(|a| a.entered) {
                self.state.stomp = None;
            }
            self.state.previous_state = ctx.peek_previous_state_name();
            // PlayerHitReactionPVPState.enter and exit; both names are that state
            let pvp = children
                .iter()
                .any(|s| matches!(ai_state_for(s), Ok(AiState::HitReactionPvp)));
            if self.state.blast_active && !pvp {
                self.player.ignore_movement = false;
                self.state.hit_reaction = None;
                self.state.blast_reaction = false;
            }
            if !self.state.blast_active && pvp || ai == AiState::HitReactionPvp {
                self.state.force_stop_action = true;
                self.state.set_sit_on_ground(false);
            }
            self.state.blast_active = pvp;
            if ai == AiState::KnockedDown {
                // PlayerKnockedDown.enter: setHitReaction("")
                self.state.blast_reaction = false;
            }
            // StateMachineComponent.actionStateChanged updates the animator before entering the AI state.
            self.animator.set_state_names(&root, &children)?;
            let old = self.state.ai;
            if old == AiState::Bumped && ai != old && self.state.bump_fall {
                fallen_on_knees(&mut self.player, rand)?;
            }
            self.state.change_ai(&mut self.player, ai);
            if old != ai {
                match ai {
                    // PlayerHitReactionState.enter: characterActions.getFirst().forceStop()
                    AiState::HitReaction => self.state.force_stop_action = true,
                    AiState::ClimbRope | AiState::ClimbDownRope => {
                        let facts = self.rope_inputs()?;
                        let multiplier =
                            self.frame_time.ok_or("missing rope frame time")?.multiplier;
                        self.state
                            .rope
                            .as_mut()
                            .ok_or("missing rope params")?
                            .enter(
                                &mut self.player,
                                multiplier,
                                &mut self.state.rope_time,
                                facts,
                            )?;
                    }
                    AiState::ClimbWall => {
                        self.state
                            .wall_climb
                            .as_mut()
                            .ok_or("missing wall climb params")?
                            .enter(
                                &mut self.player,
                                self.globals.field("runningEnduranceReduce"),
                            );
                    }
                    // ClimbThroughWindowState.enter: the get up of an earlier fall
                    AiState::ClimbWindow => {
                        self.state.variables.remove("climbwindowgetupback");
                        self.state.variables.remove("climbwindowgetupfront");
                    }
                    AiState::ClimbFence => {
                        self.state
                            .fence
                            .as_mut()
                            .ok_or("missing fence params")?
                            .enter_vault(
                                &mut self.player,
                                self.globals.field("runningEnduranceReduce"),
                                rand,
                            );
                    }
                    AiState::Bumped => {
                        // BumpedState.enter: lock the target to the body angle
                        // and restore facing via setDirectionAngle(getAnimAngle()).
                        let angle = self.animation_player.angle;
                        self.animation_player.target_angle = angle;
                        let degrees = (180.0f32 / std::f32::consts::PI) * angle;
                        let radians = (std::f64::consts::PI / 180.0) as f32 * degrees;
                        self.player.base.set_forward_direction(
                            f64::from(radians).cos() as f32,
                            f64::from(radians).sin() as f32,
                        )?;
                        if self.state.bump_fall {
                            self.state.sound_cues.push(
                                super::player_sound_cues::SoundCue::BumpFall {
                                    tree: std::mem::take(&mut self.state.trip_tree),
                                },
                            );
                            let _ = rand.next_long(i64::MAX);
                        }
                    }
                    AiState::CollideWall => {
                        if let Some(dir) = self.state.wall_contact.enter_direction() {
                            self.player.base.set_forward_iso_direction(dir)?;
                        }
                    }
                    AiState::Shove => {
                        // SwipeStatePlayer.enter plays AttackShove.
                        self.state.sound_cues.play("AttackShove");
                        let _ = rand.next_long(i64::MAX);
                    }
                    AiState::Stomp => self.state.sound_cues.play("AttackStomp"),
                    // PlayerFallingState.enter
                    AiState::Falling if self.state.height_above_floor > 1.5 => {
                        self.state.sound_cues.voice_always("DeathFall");
                    }
                    // SmashWindowState.enter
                    AiState::SmashWindow => self
                        .state
                        .sound_cues
                        .push(super::player_sound_cues::SoundCue::SmashSwing),
                    // PlayerSitOnFurnitureState.enter: the body stands where its clip starts
                    AiState::SitOnFurniture => {
                        if let Some(seat) = &self.state.seat {
                            if let Some(at) = seat.at {
                                self.climb_correction = Some((at, at));
                                let side =
                                    self.state.session_variables.get("sitonfurnituredirection");
                                let before = match side {
                                    Some(SlotValue::String(Some(v))) if v == "Left" => {
                                        seat.direction.rot_right_times(2)
                                    }
                                    Some(SlotValue::String(Some(v))) if v == "Right" => {
                                        seat.direction.rot_left_times(2)
                                    }
                                    _ => seat.direction,
                                };
                                let (x, y) = before.to_vector();
                                self.animation_player.set_target_and_current_direction(x, y);
                            }
                        }
                    }
                    // PlayerGetUpState.enter
                    AiState::GetUp => {
                        let seat = self.state.seat.as_ref();
                        let sound = match seat.filter(|_| self.state.sit_on_furniture) {
                            Some(seat) => format!("StandUp{}", seat.material),
                            None => "SurfaceStandUp".into(),
                        };
                        self.state.sound_cues.play(&sound);
                        let _ = rand.next_long(i64::MAX);
                    }
                    _ => {}
                }
            }
        }
        self.state.grapple.own = self.party();
        {
            let mut owner = Owner {
                player: &mut self.player,
                state: &mut self.state,
                ctx,
                injury_severity: self
                    .sandbox
                    .get_int("InjurySeverity")
                    .ok_or("missing InjurySeverity sandbox option")?,
                attack_block_movements: matches!(
                    self.sandbox.get("AttackBlockMovements"),
                    Some(crate::zombie::sandbox_options::Value::Boolean(true))
                ),
            };
            let mut env = Env {
                owner: &mut owner,
                rand,
            };
            self.animator.update(dt, &mut env)?;
        }
        self.finish_grapple_frame(ctx)?;
        self.apply_skeleton_flips()?;
        for event in [
            "ActiveAnimFinished",
            "ActiveAnimFinishing",
            "ActiveAnimLooped",
        ] {
            ctx.clear_event(event);
        }
        // applyDeltas: default moveDelta=1, no timed actions, local base AI states do not override deltas.
        let mut turn = if self.player.is_sprinting() {
            0.75
        } else if self.player.is_running() {
            0.8
        } else {
            self.player.base.turn_delta_normal
        };
        if (self.state.fence.is_some() && self.state.ai != AiState::ClimbFence)
            || self.state.window.is_some_and(|w| {
                w.kind == AiState::ClimbWindow && self.state.ai != AiState::ClimbWindow
            })
            || (self.state.ai == AiState::ClimbWindow && self.state.turning)
        {
            // ISClimbOverFence:getDeltaModifiers while waiting to start.
            turn = turn.max(2.0);
        }
        let twist = turn * 1.8;
        if !self.state.turning {
            turn = 0.0;
        }
        let movement_turn = 0.5;
        self.animation_player.angle_step_delta = movement_turn * turn;
        self.animation_player.angle_twist_delta = movement_turn * twist;
        self.animation_player.max_twist_angle =
            (std::f64::consts::PI / 180.0) as f32 * self.state.max_twist;
        let allows_twist = self.allows_twist();
        let shoulder_weight = if self.player.aiming {
            1.0
        } else if self.player.sneaking {
            0.6
        } else {
            0.75
        };
        self.animation_player.update_forward_direction(
            self.player.base.forward_direction,
            allows_twist,
            shoulder_weight,
        );
        {
            let mut owner = Owner {
                player: &mut self.player,
                state: &mut self.state,
                ctx,
                injury_severity: self
                    .sandbox
                    .get_int("InjurySeverity")
                    .ok_or("missing InjurySeverity sandbox option")?,
                attack_block_movements: matches!(
                    self.sandbox.get("AttackBlockMovements"),
                    Some(crate::zombie::sandbox_options::Value::Boolean(true))
                ),
            };
            let mut env = Env {
                owner: &mut owner,
                rand,
            };
            self.animator.update_animation_player(dt, &mut env)?;
        }
        self.apply_skeleton_flips()?;
        // AnimationPlayer.updateAnimation_StandardAnimation: tracks are advanced above;
        // capture first-frame normalization before evaluating this frame's pose. DoAngles
        // and root displacement precede the twist/reparent and final model/skin stages.
        let skinning = self
            .clips
            .skinning_data()
            .ok_or("missing Human skinning data")?;
        let normalize = self
            .animation_player
            .standard_pose_needs_first_frame(skinning);
        self.animation_player.do_angles(dt);
        self.animator
            .calculate_deferred_movement_with_normalization(
                &mut self.animation_player,
                normalize,
            )?;
        self.animation_player.set_pose_aiming(self.player.aiming);
        self.animation_player.update_standard_pose_from_clips(
            &self.clips,
            self.animator.tracks(),
            true,
        )?;
        Ok(())
    }

    /// zombie.characters.IsoPlayer.allowsTwist: 3940-3948
    fn allows_twist(&self) -> bool {
        // isAttacking: attackType != NONE, which bare hands and firearms never leave
        let attacking = self.state.melee_attack.is_some();
        let performing_an_action = View {
            player: &self.player,
            state: &self.state,
        }
        .get_variable("IsPerformingAnAction")
        .is_some_and(|v| matches!(v.value, SlotValue::Bool(true)));
        if attacking
            || self.state.knocked_down
            || self.state.ai == AiState::GetUp
            || performing_an_action
        {
            false
        } else if self.player.aiming {
            true
        } else if self.player.sneaking {
            false
        } else {
            // IsoGameCharacter.isTwisting
            pz_math::rad_to_deg(self.animation_player.target_twist_angle).abs() > 1.0
        }
    }

    /// This side of a grapple as the other reads it
    fn party(&self) -> super::grapple::Party {
        let p = &self.player.base.moving;
        let mut forward = Vector2::default();
        forward.set_length_and_direction(self.animation_player.angle, 1.0);
        super::grapple::Party {
            position: [p.x, p.y, p.z],
            forward,
            on_floor: self.player.on_floor,
            fall_on_front: self.state.fall_on_front,
            skeleton: false,
            moving: self.player.player_moving,
            throwing: false,
        }
    }

    /// What the grapple's animation asked of the player (setTargetAndCurrentDirection), then
    /// IsoGameCharacter.updateInternal: a grapple with neither an animation nor an action state for it is let go.
    fn finish_grapple_frame(&mut self, ctx: &ActionContext) -> Result<(), String> {
        if let Some(dir) = self.state.grapple.turned.take() {
            self.player.base.set_forward_direction(dir.x, dir.y)?;
            self.animation_player
                .set_target_and_current_direction(dir.x, dir.y);
        }
        let playing = self.animator.tracks().iter().any(|t| t.is_grappler());
        let state = ctx.get_current_state();
        let g = &mut self.state.grapple;
        g.grapple_anim = playing;
        if g.grappling && !playing && !g.grab_anim && !state.is_some_and(|s| s.is_grappler_state) {
            g.let_go_of_grappled("Aborted");
        }
        self.player.grappling = g.grappling;
        let g = &self.state.grapple;
        let told = [
            ("grapple.on", g.grappling),
            ("grapple.dragging", g.is_dragging_corpse()),
            ("grapple.picking", g.picking_up_body),
            ("grapple.putting", g.putting_down_body),
            ("grapple.backwards", self.player.animating_backwards),
            ("grapple.state", self.state.ai == AiState::DraggingCorpse),
        ];
        for (name, on) in told {
            self.state
                .set_shared(name, on.then_some(SlotValue::Bool(true)));
        }
        self.state.grapple.own = self.party();
        Ok(())
    }

    /// IsoGameCharacter.pickUpCorpse(body, dragType) from `body.Grappled` on, once the corpse stands again as the zombie
    /// `target`: false when the player's traits make them too weak.
    pub fn grapple_corpse(&mut self, target: super::grapple::Party, kind: &str) -> bool {
        if !self.can_grapple_corpse() {
            self.state.grapple.reject();
            return false;
        }
        let own = self.party();
        let bearing = self.state.grapple.accept(own, target, kind);
        let bearing = SlotValue::Float(bearing);
        self.state
            .variables
            .insert("bearingfromgrappledtarget".into(), bearing);
        self.player.grappling = true;
        self.state.grapple.do_grapple = false;
        true
    }

    /// calculateGrappleEffectivenessFromTraits against BaseGrappleable.Grappled's 0.5, and a player free to grab
    pub fn can_grapple_corpse(&self) -> bool {
        let player = &self.player;
        !self.state.grapple.grappling
            && !player.is_dead()
            && !player.in_vehicle
            && super::grapple::effectiveness_from_traits(|t| player.has_trait(t)) >= 0.5
    }

    /// IsoGameCharacter.isTurning
    pub fn is_turning(&self) -> bool {
        self.state.turning
    }

    pub fn grapple(&self) -> &super::grapple::Grapple {
        &self.state.grapple
    }

    /// The host's side: where the grappled one is, and what it was told (`target_sets`, `let_go`)
    pub fn grapple_mut(&mut self) -> &mut super::grapple::Grapple {
        &mut self.state.grapple
    }

    /// IsoGameCharacter.setDoGrappleLetGo
    pub fn let_go_of_corpse(&mut self) {
        self.state.grapple.set_do_continue(false);
    }

    /// The end of IsoGameCharacter.throwGrappledTargetOutWindow, throwGrappledOverFence and throwGrappledIntoInventory:
    /// the player turns to `forward`, lets go and is marked as throwing
    pub fn throw_corpse(
        &mut self,
        forward: Vector2,
        to: super::grapple::Throw,
    ) -> Result<(), String> {
        self.player
            .base
            .set_forward_direction(forward.x, forward.y)?;
        let g = &mut self.state.grapple;
        g.do_grapple = false;
        g.set_do_continue(false);
        match to {
            super::grapple::Throw::OutWindow => g.throw_out_window = true,
            super::grapple::Throw::OverFence => g.throw_over_fence = true,
            super::grapple::Throw::IntoContainer => g.throw_into_container = true,
        }
        Ok(())
    }

    fn apply_skeleton_flips(&mut self) -> Result<(), String> {
        for (track, bone) in std::mem::take(&mut self.state.skeleton_flips) {
            let dir = self.player.base.forward_direction;
            self.animation_player
                .set_target_and_current_direction(dir.x, dir.y);
            let track = self
                .animator
                .track_mut(track)
                .ok_or("skeleton flip event track was removed")?;
            self.animation_player
                .turn_around_flip_skeleton(track, &bone)?;
        }
        Ok(())
    }

    pub fn set_equipment_facts(
        &mut self,
        weapon: super::player_equipment::EquipmentWeaponType,
        movement: super::player_equipment::EquipmentMovement,
    ) {
        self.state.equipment_weapon = weapon.weapon;
        self.state.ranged_weapon = weapon.ranged_weapon;
        self.state.equipment_gloves = if movement.awkward_gloves {
            WallClimbGloves::Awkward
        } else if movement.wearing_gloves {
            WallClimbGloves::Ordinary
        } else {
            WallClimbGloves::None
        };
    }

    pub fn set_inventory_action(&mut self, action: Option<(&'static str, &'static str)>) {
        if !self.hit_reaction_active() {
            self.state.inventory_action = action;
        }
    }

    /// What the session's Lua asked of the fitness state.
    pub fn request_exercise(&mut self, request: super::exercise::ExerciseRequest) {
        self.state.exercise.take(request.set);
        // NOT PORTED: petting, milking and shearing an animal; entering those states would stop the player
        let animal = ["petanimal", "milkanimal", "shearanimal"];
        let mut others = request.others;
        others.retain(|(name, _)| !animal.contains(&name.as_str()));
        for (name, value) in &others {
            // IsoGameCharacter.setSitOnGround
            if name == "sitonground" {
                self.state.sit_on_ground = *value == SlotValue::Bool(true);
            }
        }
        self.state.session_variables.extend(others);
        if let Some(hands) = request.hands {
            self.state.hand_models = hands;
        }
        if let Some(models) = request.attached {
            self.state.attached_models = models;
        }
        if request.seat.is_some() {
            self.state.seat = request.seat;
        }
        if request.start {
            self.player.action_context.report_event("EventFitness");
        }
        for event in request.reported {
            // NOT PORTED: the states of the others the player's graph listens to (EventGetOnBed).
            // Entering one would stop the player, so they are left out.
            let known = [
                "EventSitOnGround",
                "EventSitOnFurniture",
                "EventEmote",
                "EventDoExt",
                "EventFishing",
                "EventForceOpenDoorLeft",
                "EventForceOpenDoorRight",
                "EventForceOpenGarageDoor",
                "EventForceOpenWindow",
            ];
            if known.iter().any(|k| event.eq_ignore_ascii_case(k)) {
                self.player.action_context.report_event(&event);
            }
        }
    }

    /// PlayerEmoteState.execute and ForceOpenState.execute: IsoPlayer.pressedCancelAction
    pub fn cancel_emote(&mut self) {
        if self.state.ai == AiState::ForceOpen {
            for part in ["doorleft", "doorright", "garagedoor", "window"] {
                let off = Some(SlotValue::Bool(false));
                self.state.set_shared(&format!("bforceopen{part}"), off);
            }
        }
        if self.state.emote {
            let off = Some(SlotValue::Bool(false));
            self.state.set_shared("emoteplaying", off);
        }
    }

    /// IsoPlayer.updateExt. NOT PORTED: the zombies in sight (the counter stays 0 here) and those that chase, which keep
    /// the character's hands still.
    fn update_ext(&mut self, multiplier: f32, rand: Option<&mut RandAbstract<Random>>) {
        if self.player.sneaking || self.player.grappling {
            return;
        }
        let still = self.animator.contains_any_idle_nodes() || self.state.sit_on_ground;
        self.state.ext_update_count += multiplier / 0.8;
        if !still {
            self.state.ext_update_count = 0.0;
        }
        if self.state.ext_update_count <= 5000.0 {
            return;
        }
        self.state.ext_update_count = 0.0;
        let Some(rand) = rand else { return };
        if self.player.stats.num_visible_zombies == 0 && rand.next_bool(3) && still {
            let ext = super::player_fidget::on_idle_perform_fidgets(
                &self.player.moodles,
                &self.player.body_damage.body_parts,
                self.state.sit_on_ground,
                self.state.equipment_weapon.is_empty(),
                rand,
            );
            self.state
                .set_shared("ext", Some(SlotValue::String(Some(ext))));
            self.player.action_context.report_event("EventDoExt");
        }
    }

    /// The items attached to the body.
    pub fn attached_models(&self) -> &[super::exercise::AttachedModel] {
        &self.state.attached_models
    }

    /// The models the timed action in progress puts in the hands, in place of what they hold.
    pub fn hand_models(&self) -> &super::exercise::HandModels {
        &self.state.hand_models
    }

    /// IsoGameCharacter.isSittingOnFurniture
    pub fn is_sitting_on_furniture(&self) -> bool {
        self.state.sit_on_furniture
    }

    /// PlayerSitOnFurnitureState.getUp, for a zombie seen next to the player
    pub fn get_up_quick(&mut self) {
        if self.state.ai == AiState::SitOnFurniture {
            self.state.stop_actions = true;
            for name in ["forcegetup", "getupquick"] {
                self.state.set_shared(name, Some(SlotValue::Bool(true)));
            }
            self.player.pressed_run_button = Some(true);
        }
    }

    pub fn take_left_seat(&mut self) -> Option<super::exercise::Seat> {
        self.state.left_seat.take()
    }

    /// ModelSlotRenderData.adjustForSittingOnFurniture: the height the seated body is drawn at
    pub fn drawn_height(&self) -> f32 {
        let z = self.player.base.moving.z;
        let Some(seat) = self
            .state
            .seat
            .as_ref()
            .filter(|_| self.state.sit_on_furniture)
        else {
            return z;
        };
        let side = match self.state.session_variables.get("sitonfurnituredirection") {
            Some(SlotValue::String(Some(v))) => v.as_str(),
            _ => "",
        };
        let getting_up = self.state.ai == AiState::GetUp;
        let (node, mut lerp) = if getting_up {
            let quick = self.state.get_up_quick == Some(true);
            let quick = if quick { "Quick" } else { "" };
            (format!("fromSitOnFurniture{side}{quick}"), 0.0f32)
        } else {
            (format!("SitOnFurniture{side}"), 1.0)
        };
        let fraction = self.animator.node_track_fraction(&node);
        let started = self.state.session_variables.get("sitonfurniturestarted")
            == Some(&SlotValue::Bool(true));
        if fraction < 0.0 && !started {
            lerp = 1.0 - lerp;
        }
        if fraction >= 0.0 {
            lerp = if getting_up {
                1.0 - if fraction >= 0.63 {
                    1.0
                } else if fraction >= 0.48 {
                    (fraction - 0.48) / 0.15
                } else {
                    0.0
                }
            } else if (0.27..=0.43).contains(&fraction) {
                (fraction - 0.27) / 0.16
            } else if fraction >= 0.43 {
                1.0
            } else {
                0.0
            };
        }
        let to = seat.square.2 as f32 + seat.height;
        z + (to - z) * lerp
    }

    /// IsoGameCharacter.isSitOnGround
    pub fn is_sit_on_ground(&self) -> bool {
        self.state.sit_on_ground
    }

    /// What the fitness state and its animation did since the last call.
    pub fn exercise_news(&mut self) -> super::exercise::ExerciseNews {
        super::exercise::ExerciseNews {
            set: self.state.exercise.give(),
            events: std::mem::take(&mut self.state.exercise_events),
            state: self.player.action_context.get_current_state_name(),
            force_stop: std::mem::take(&mut self.state.force_stop_action),
            stop_actions: std::mem::take(&mut self.state.stop_actions),
            others: std::mem::take(&mut self.state.shared_news),
            emote: self.state.emote,
            seat_steps: self.seat_steps,
            context_key: None,
        }
    }

    pub fn pose(&self) -> Option<&SkeletonPose> {
        self.animation_player.standard_pose()
    }
    pub fn skin_palette(&self, target: &SkinningData) -> Result<Vec<Matrix4f>, String> {
        self.animation_player.standard_skin_transforms(target)
    }
    pub fn rendered_angle(&self) -> f32 {
        self.animation_player.get_rendered_angle()
    }
    pub fn action_state(&self) -> String {
        self.player.action_context.get_current_state_name()
    }
    /// Caller has already validated an actual low hoppable object and both
    /// resident, unobstructed same-level floor squares. Only ordinary
    /// stationary, unarmed initiation is currently supported; a crouching player climbs as in the original.
    pub fn request_low_fence_climb(&mut self, start: Square, end: Square) -> Result<(), String> {
        self.validate_stationary_adjacent_action(start)?;
        self.state.fence = Some(LowFenceClimb::new(start, end)?);
        Ok(())
    }

    /// The player walks, aims, lies or does something else than stand, so the original does nothing with an order
    /// to work a window: walking and aiming stop ISOpenCloseWindow, and only the idle state answers EventOpenWindow
    /// and EventCloseWindow (ActionContext.postUpdateInternal drops the event in any other).
    pub fn window_order_ignored(&self) -> bool {
        self.hit_reaction_active()
            || self.state.ai != AiState::Idle
            || self.player.player_moving
            || self.player.aiming
            || self.player.is_running()
            || self.player.is_sprinting()
            || self.player.has_path
            || self.player.ignore_movement
            || self.player.block_movement
    }

    fn validate_stationary_adjacent_action(&self, start: Square) -> Result<(), String> {
        self.validate_adjacent_action(start, false)
    }

    fn validate_adjacent_action(&self, start: Square, walking: bool) -> Result<(), String> {
        if self.hit_reaction_active()
            || self.frame_time.is_some()
            || self.state.fence.is_some()
            || self.state.wall_climb.is_some()
            || self.state.rope.is_some()
            || self.state.window.is_some()
            || !(self.state.ai == AiState::Idle || walking && self.state.ai == AiState::Movement)
            || self.player.current_square != Some(start)
            || (self.player.player_moving && !walking)
            || self.player.aiming
            || (self.player.is_running() && !walking)
            || self.player.is_sprinting()
            || self.player.force_aim
            || self.player.force_run
            || self.player.force_sprint
            || self.player.ignore_movement
            || self.player.block_movement
            || self.player.has_path
            || self.player.on_floor
            || self.player.falling
            || self.player.asleep
            || self.player.is_dead()
            || self.player.in_vehicle
            || self.player.grappling
            || self.player.timed_action_active
        {
            return Err(not_ported(
                "low fence requires a stationary ordinary standing local player",
            ));
        }
        Ok(())
    }

    /// Only the state-owned collision span, never global noclip. Extended
    /// window spans must be validated by the scene's counter geometry.
    pub fn collision_ignore_span(&self) -> Option<(Square, Square)> {
        if self.state.sit_on_furniture {
            // IsoGameCharacter.shouldIgnoreCollisionWithSquare: that of the furniture
            let seat = self.state.seat.as_ref()?;
            let at = self.climb_correction.map(|(at, _)| at);
            let own = match at {
                Some(at) => Some((at[0].floor() as i32, at[1].floor() as i32, seat.square.2)),
                None => self.player.current_square,
            };
            return Some((own?, seat.square));
        }
        if self.state.ai == AiState::ClimbWall {
            return self
                .state
                .wall_climb
                .as_ref()
                .filter(|w| w.success)
                .map(|w| (w.start, w.end));
        }
        if self.state.ai == AiState::ClimbWindow {
            return self
                .state
                .window
                .map(|w| (w.span.start, w.counter_landing.unwrap_or(w.span.end)));
        }
        if self.state.ai != AiState::ClimbFence {
            return None;
        }
        self.state.fence.map(|f| (f.start, f.end))
    }

    /// IsoMovingObject.checkVaultOver: direct state request, no Lua facing wait.
    /// The caller supplies the actual collision-selected, safe low-fence span.
    pub fn request_auto_vault(&mut self, start: Square, end: Square) -> Result<bool, String> {
        if self.hit_reaction_active()
            || self.frame_time.is_none()
            || !self.input_prepared
            || self.state.ai != AiState::Movement
            || self.state.fence.is_some()
            || self.state.window.is_some()
            || self.state.wall_climb.is_some()
            || self.state.collide_wall
            || self.state.bump_side.is_some()
            || self.player.is_falling()
            || self.player.is_dead()
            || self.player.on_floor
            || self.player.grappling
            || self.player.aiming
            || self.player.sneaking
            || self.player.timed_action_active
            || self.player.current_square != Some(start)
            || !(self.player.is_running() || self.player.is_sprinting())
        {
            return Ok(false);
        }
        let mut fence = LowFenceClimb::new(start, end)?;
        fence.vault_run = self.player.is_running();
        fence.vault_sprint = self.player.is_sprinting();
        fence.event_reported = true;
        self.state.fence = Some(fence);
        self.player.action_context.report_event("EventClimbFence");
        Ok(true)
    }

    pub fn take_landing_impact(&mut self) -> Option<(FallDamage, LandingImpact)> {
        self.state.last_landing.take()
    }
    pub fn height_fall_active(&self) -> bool {
        self.player.last_fall_speed > 0.0
            || self.state.knocked_down
            || matches!(
                self.state.ai,
                AiState::Falling | AiState::KnockedDown | AiState::OnGround
            )
            || (self.state.ai == AiState::GetUp && self.state.was_knocked_down)
    }

    pub fn fence_climb_pending_or_active(&self) -> bool {
        self.state.fence.is_some() || self.state.wall_climb.is_some()
    }

    pub fn request_tall_wall_climb(
        &mut self,
        start: Square,
        end: Square,
        nearby_zombie_penalty: f32,
        rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        // the idle, movement and run states all go to climbwall at EventClimbWall; IsoPlayer.canClimbOverWall refuses
        // only a sprint
        self.validate_adjacent_action(start, true)?;
        let easy_climbing = match self.sandbox.get("EasyClimbing") {
            Some(crate::zombie::sandbox_options::Value::Boolean(v)) => *v,
            _ => return Err("missing EasyClimbing".into()),
        };
        let wall = WallClimb::new(
            start,
            end,
            &self.player,
            WallClimbInputs {
                easy_climbing,
                nearby_zombie_penalty,
                gloves: self.state.equipment_gloves,
            },
            rand,
        )?;
        self.player.base.set_forward_iso_direction(wall.dir)?;
        self.state.wall_climb = Some(wall);
        self.player.action_context.report_event("EventClimbWall");
        Ok(())
    }

    fn rope_inputs(&self) -> Result<WallClimbInputs, String> {
        let easy_climbing = match self.sandbox.get("EasyClimbing") {
            Some(crate::zombie::sandbox_options::Value::Boolean(v)) => *v,
            _ => return Err("missing EasyClimbing".into()),
        };
        Ok(WallClimbInputs {
            easy_climbing,
            nearby_zombie_penalty: self.state.rope_penalty,
            gloves: self.state.equipment_gloves,
        })
    }

    /// A scene-validated resident column and concrete original exit.
    /// The original window grab event reverses the body and flips the skeleton.
    pub fn request_rope(
        &mut self,
        bottom: Square,
        top: Square,
        dir: IsoDirections,
        exit_span: (Square, Square),
        exit: RopeExit,
        up: bool,
    ) -> Result<(), String> {
        if bottom.0 != top.0
            || bottom.1 != top.1
            || bottom.2 >= top.2
            || exit_span.0 != top
            || !matches!(exit, RopeExit::Fence | RopeExit::OpenWindow)
        {
            return Err("invalid rope route".into());
        }
        LowFenceClimb::new(exit_span.0, exit_span.1)?;
        let start = self
            .player
            .current_square
            .ok_or("missing rope start square")?;
        self.validate_stationary_adjacent_action(start)?;
        if up {
            if start.0 != top.0 || start.1 != top.1 || start.2 < bottom.2 || start.2 >= top.2 {
                return Err("rope ascent start outside column".into());
            }
            self.state.rope = Some(RopeClimb::new(
                (top.0, top.1),
                dir,
                RopeDirection::Up,
                top.2,
                exit,
            )?);
            self.state.rope_exit = Some(exit_span);
            self.player.action_context.report_event("EventClimbRope");
        } else {
            if start != exit_span.1 {
                return Err("unsupported rope descent entry".into());
            }
            if exit == RopeExit::OpenWindow {
                let mut w = WindowAction::new(start, top, AiState::ClimbWindow)?;
                w.span.to_rope = true;
                self.state.window = Some(w);
            } else {
                let mut f = LowFenceClimb::new(start, top)?;
                f.to_rope = true;
                self.state.fence = Some(f);
            }
            self.state.rope = Some(RopeClimb::new(
                (top.0, top.1),
                dir,
                RopeDirection::Down,
                bottom.2,
                RopeExit::Undefined,
            )?);
        }
        Ok(())
    }

    pub fn rope_pending_or_active(&self) -> bool {
        self.state.rope.is_some()
    }
    pub fn rope_active(&self) -> bool {
        self.state.ai.is_rope()
    }

    pub fn tall_wall_success(&self) -> Option<bool> {
        self.state.wall_climb.as_ref().map(|w| w.success)
    }

    /// IsoMovingObject.checkHitWall, after the actual axis collision resolution
    /// and before the action-context/animation stage. Scene supplies original
    /// current square wall mask, collided door identity and auto-vault result.
    pub fn apply_wall_contact(&mut self, contact: WallContact) -> Result<bool, String> {
        if self.frame_time.is_none() || !self.input_prepared {
            return Err("wall contact outside prepared movement frame".into());
        }
        self.state.wall_contact = contact;
        if !contact.any() {
            if self.state.ai != AiState::CollideWall {
                self.state.collide_wall = false;
            }
            return Ok(false);
        }
        if self.hit_reaction_active()
            || self.player.is_falling()
            || self.player.is_dead()
            || self.state.death_from_fall
        {
            return Ok(false);
        }
        if self.state.collide_wall
            || !self.player.is_sprinting()
            || !contact.valid(self.player.base.forward_iso_direction())
        {
            return Ok(false);
        }
        self.state.collide_wall = true;
        self.state.last_collide_time = 70.0;
        self.player.action_context.report_event("collideWithWall");
        Ok(true)
    }

    /// IsoMovingObject.separate's ordinary local unarmed character bump.
    /// Actual contact and relative facing are scene-owned. The returned
    /// target-side reaction must be applied to that actor, not synthesized
    /// from merely being near a zombie.
    pub fn apply_character_contact(
        &mut self,
        facts: CharacterContact,
        rand: &mut RandAbstract<Random>,
    ) -> Result<Option<CharacterBump>, String> {
        if self.frame_time.is_none() || !self.input_prepared {
            return Err("character contact outside prepared movement frame".into());
        }
        Self::apply_character_contact_at_stage(&mut self.state, &mut self.player, facts, rand)
    }

    fn apply_character_contact_at_stage(
        state: &mut AnimState,
        player: &mut LocalPlayer,
        facts: CharacterContact,
        rand: &mut RandAbstract<Random>,
    ) -> Result<Option<CharacterBump>, String> {
        if !facts.x.is_finite() || !facts.y.is_finite() {
            return Err("non-finite character contact".into());
        }
        if state.hit_reaction.is_some() || player.is_falling() {
            return Ok(None);
        }
        if facts.reanimated_grapple_only
            || player.walk_speed <= 0.2
            || player.running_time <= 0.5
            || state.bumped_character == Some(facts.id)
        {
            return Ok(None);
        }
        let was_bumped = !player.on_floor
            && (state.bumped_character.is_some() || facts.recent_bump || player.is_sprinting())
            && !facts.npc_player;
        let mut fall = false;
        if was_bumped {
            state.bump_count += 1;
            let p = &*player;
            let chance = bump_fall_bound(BumpChance {
                count: state.bump_count,
                fitness: p.perk_level("Fitness"),
                strength: p.perk_level("Strength"),
                drunk: p.moodles.get_moodle_level(MoodleType::Drunk),
                clumsy: p.has_trait("Clumsy"),
                graceful: p.has_trait("Graceful"),
                very_underweight: p.has_trait("Very Underweight"),
                underweight: p.has_trait("Underweight"),
                obese: p.has_trait("Obese"),
                overweight: p.has_trait("Overweight"),
                torso_pain: p.body_damage.body_parts[7].get_additional_pain(true),
            });
            // Java evaluates Rand.Next before the unconditional sprint fall.
            fall = rand.next(chance) == 0 || p.is_sprinting();
            if fall {
                state.bump_done = false;
                state.bump_fall = true;
            }
        } else {
            state.bump_count = 0;
        }
        state.bumped_character = Some(facts.id);
        let side = bump_side(
            player.base.forward_iso_direction(),
            player.base.moving.x - facts.x,
            player.base.moving.y - facts.y,
        );
        if state.bump_side.is_none() {
            state.bump_staggered = true;
        }
        state.bump_side = Some(side);
        if was_bumped {
            player.action_context.report_event("wasBumped");
        }
        Ok(Some(CharacterBump {
            target_id: facts.id,
            player_side: side,
            target_side: if facts.from_behind {
                side.opposite()
            } else {
                side
            },
            target_hit_from_behind: facts.from_behind,
            report_was_bumped: was_bumped,
            fall,
        }))
    }

    /// IsoPlayer.updateInternal2 tree/collapsed-fence sprint trip. Caller
    /// invokes this only after the real original sprint downgrade predicate.
    /// There is no random chance in this branch.
    pub fn request_tree_trip(&mut self) -> Result<(), String> {
        self.state.trip_tree = true;
        if self.frame_time.is_none() {
            return Err("tree trip outside movement frame".into());
        }
        self.player.force_sprint = false;
        if self.state.bump_side.is_none() {
            self.state.bump_staggered = true;
        }
        self.state.bump_side = Some(BumpSide::Left);
        self.state.bump_done = false;
        self.state.bump_fall = true;
        self.player.action_context.report_event("wasBumped");
        Ok(())
    }
    /// Request the original adjacent window timed action, with scene-owned
    /// object validation (unlocked, unbarricaded, no occupants/alarm branch).
    pub fn request_window_toggle(
        &mut self,
        start: Square,
        end: Square,
        open: bool,
    ) -> Result<(), String> {
        self.request_window_toggle_with_lock(start, end, open, false, false, false)
    }
    /// OpenWindowState uses the current square's exterior flag (not the absence of a room).
    /// The scene supplies the selected object's lock flags and excludes other unsafe branches.
    pub fn request_window_toggle_with_lock(
        &mut self,
        start: Square,
        end: Square,
        open: bool,
        locked: bool,
        permanent: bool,
        exterior: bool,
    ) -> Result<(), String> {
        if !open && permanent {
            return Err(not_ported("permanently locked open window close"));
        }
        self.request_window_action(
            start,
            end,
            if open {
                AiState::OpenWindow
            } else {
                AiState::CloseWindow
            },
        )?;
        let w = self
            .state
            .window
            .as_mut()
            .ok_or("missing requested window")?;
        w.locked = locked;
        w.permanent = permanent;
        w.exterior = exterior;
        Ok(())
    }
    /// Scene must validate an open, intact, safe same-level window, no
    /// occupants, glass, obstacles, ropes or heavy equipped items.
    pub fn request_open_window_climb(&mut self, start: Square, end: Square) -> Result<(), String> {
        self.request_window_climb_with_glass(start, end, false)
    }
    pub fn request_window_climb_with_glass(
        &mut self,
        start: Square,
        end: Square,
        glass_remaining: bool,
    ) -> Result<(), String> {
        self.request_window_action(start, end, AiState::ClimbWindow)?;
        self.state
            .window
            .as_mut()
            .ok_or("missing requested window")?
            .glass_remaining = glass_remaining;
        Ok(())
    }
    /// ClimbThroughWindowState.enter without a floor on the other side.
    pub fn request_window_fall(
        &mut self,
        start: Square,
        end: Square,
        glass_remaining: bool,
    ) -> Result<(), String> {
        self.request_window_climb_with_glass(start, end, glass_remaining)?;
        self.state
            .window
            .as_mut()
            .ok_or("missing requested window")?
            .fall = true;
        Ok(())
    }
    /// ClimbThroughWindowState positioning: adjacent opening identity and
    /// scene-validated free landing after a contiguous solidtrans row.
    pub fn request_window_counter_climb(
        &mut self,
        start: Square,
        opposite: Square,
        landing: Square,
        glass_remaining: bool,
    ) -> Result<(), String> {
        let span = LowFenceClimb::new(start, opposite)?;
        let dx = i64::from(landing.0) - i64::from(start.0);
        let dy = i64::from(landing.1) - i64::from(start.1);
        let along = dx * i64::from(span.dir.dx()) + dy * i64::from(span.dir.dy());
        if landing.2 != start.2
            || along < 2
            || dx != along * i64::from(span.dir.dx())
            || dy != along * i64::from(span.dir.dy())
        {
            return Err("counter landing must extend the adjacent cardinal opening".into());
        }
        self.request_window_climb_with_glass(start, opposite, glass_remaining)?;
        self.state
            .window
            .as_mut()
            .ok_or("missing requested counter window")?
            .counter_landing = Some(landing);
        Ok(())
    }
    pub fn request_window_smash(&mut self, start: Square, end: Square) -> Result<(), String> {
        self.request_window_smash_with_floor_glass(start, end, false)
    }
    pub fn request_window_smash_with_floor_glass(
        &mut self,
        start: Square,
        end: Square,
        spawn_floor_glass: bool,
    ) -> Result<(), String> {
        self.request_window_action(start, end, AiState::SmashWindow)?;
        self.state
            .window
            .as_mut()
            .ok_or("missing requested window")?
            .spawn_floor_glass = spawn_floor_glass;
        Ok(())
    }
    /// IsoGameCharacter.smashCarWindow, `toward` the vehicle: no window of the map, so no scene change.
    pub fn request_car_window_smash(&mut self, toward: (f32, f32)) -> Result<(), String> {
        let start = self.player.current_square.ok_or("no square")?;
        let dir = if toward.0.abs() > toward.1.abs() {
            (toward.0.signum() as i32, 0)
        } else {
            (0, if toward.1 < 0.0 { -1 } else { 1 })
        };
        let end = (start.0 + dir.0, start.1 + dir.1, start.2);
        self.request_window_action(start, end, AiState::SmashWindow)?;
        let w = self.state.window.as_mut().ok_or("missing window params")?;
        w.car = Some(toward);
        Ok(())
    }
    /// How many of them landed: `window.hit(owner)` is the session's.
    pub fn car_blows(&self) -> u32 {
        self.state.car_blows
    }
    pub fn request_window_remove_glass(
        &mut self,
        start: Square,
        end: Square,
    ) -> Result<(), String> {
        self.request_window_aux(start, end, WindowAuxAction::RemoveGlass)
    }
    pub fn request_window_aux(
        &mut self,
        start: Square,
        end: Square,
        action: WindowAuxAction,
    ) -> Result<(), String> {
        let duration = action.duration(
            self.player.perk_level("Woodwork"),
            self.player.has_trait("Handy"),
        );
        self.request_window_aux_duration(start, end, action, duration)
    }
    /// Scoped timed-action caller supplies the original adjusted integer maxTime.
    pub fn request_window_aux_duration(
        &mut self,
        start: Square,
        end: Square,
        action: WindowAuxAction,
        duration: f32,
    ) -> Result<(), String> {
        if !duration.is_finite() || duration < 0.0 {
            return Err("invalid window action duration".into());
        }
        self.request_window_action(start, end, AiState::WindowAux)?;
        let w = self
            .state
            .window
            .as_mut()
            .ok_or("missing requested window")?;
        w.aux = Some(AdjacentAction::Window(action));
        w.aux_duration = duration;
        Ok(())
    }
    /// Original ISPickupBrokenGlass, bounded to a stationary same-square
    /// or cardinal adjacent floor object validated as reachable by the caller.
    /// This action never owns a collision traversal span.
    pub fn request_floor_glass_pickup(&mut self, start: Square, end: Square) -> Result<(), String> {
        if start == end {
            if self.state.window_mutation.is_some() || self.state.floor_glass_pickup.is_some() {
                return Err("previous adjacent action mutation not consumed".into());
            }
            self.validate_stationary_adjacent_action(start)?;
            // The common timed-action storage retains the two square
            // identities, but never uses this as traversal geometry.
            let span = LowFenceClimb {
                start,
                end,
                dir: self.player.base.forward_iso_direction(),
                event_reported: false,
                started: false,
                finished: false,
                voice_played: false,
                vault_run: false,
                vault_sprint: false,
                vault_fall: false,
                to_rope: false,
            };
            self.state.window = Some(WindowAction::with_span(span, AiState::WindowAux));
        } else {
            self.request_window_action(start, end, AiState::WindowAux)?;
        }
        let w = self
            .state
            .window
            .as_mut()
            .ok_or("missing floor glass pickup action")?;
        w.aux = Some(AdjacentAction::PickupFloorGlass);
        w.aux_duration = 100.0;
        Ok(())
    }

    /// Complete only after the timed action; the scene/inventory owner
    /// validates the debris object and creates the actual moveable item.
    pub fn take_floor_glass_pickup(&mut self) -> Option<(Square, Square)> {
        self.state.floor_glass_pickup.take()
    }
    fn request_window_action(
        &mut self,
        start: Square,
        end: Square,
        kind: AiState,
    ) -> Result<(), String> {
        if self.state.window_mutation.is_some() || self.state.floor_glass_pickup.is_some() {
            return Err("previous adjacent action mutation not consumed".into());
        }
        // Same stationary admission as the bounded fence path, without
        // installing a fence or changing its state machine.
        self.request_low_fence_climb(start, end)?;
        self.state.fence = None;
        self.state.window = Some(WindowAction::new(start, end, kind)?);
        Ok(())
    }
    /// The animation variable ClimbFenceStarted or ClimbWindowStarted: the climb owns the player.
    pub fn climbing_fence_or_window(&self) -> bool {
        matches!(self.state.ai, AiState::ClimbFence | AiState::ClimbWindow)
    }
    /// The two squares of the window the player is climbing through.
    pub fn climb_window_squares(&self) -> Option<(Square, Square)> {
        let w = self.state.window?;
        (self.state.ai == AiState::ClimbWindow).then_some((w.span.start, w.span.end))
    }
    /// The zombies standing on those squares, in the order of the world's list.
    pub fn set_climb_zombies(&mut self, zombies: Vec<ClimbZombie>) {
        self.state.climb_zombies = zombies;
    }
    pub fn window_action_pending_or_active(&self) -> bool {
        self.state.window.is_some()
    }
    /// Scene consumes exactly once after the actual success or lock-break animation event.
    pub fn take_window_mutation(&mut self) -> Option<(Square, Square, WindowMutation)> {
        self.state.window_mutation.take()
    }
    /// Cancels opening/closing or a pending traversal; active traversal
    /// requires a valid scene span and cannot be safely cancelled midair.
    pub fn cancel_window_action(&mut self) {
        if self.state.ai == AiState::ClimbWindow {
            return;
        }
        if self.state.ai.is_window() {
            if let Some(w) = self.state.window.as_mut() {
                w.operating = false;
            }
        } else if self
            .state
            .window
            .is_some_and(|w| !w.span.event_reported || w.aux.is_some())
        {
            self.state.window = None;
            self.state.rope = None;
            self.state.rope_exit = None;
        }
    }

    /// Absolute current and next XY after state execute. Do not add the
    /// previous root delta again when this correction is present.
    pub fn climb_movement_correction(&self) -> Option<([f32; 2], [f32; 2])> {
        self.climb_correction
    }
    /// Actual selected LiveAnimNode.getAnimName values in the root layer.
    /// Excludes inactive nodes retained only for transition blend-out.
    pub fn active_root_animations(&self) -> Vec<String> {
        self.animator
            .root_layer()
            .get_live_anim_nodes()
            .iter()
            .filter(|node| node.is_active())
            .map(|node| self.animator.node_anim_name(node))
            .collect()
    }
    /// Original timed-action animations are a child layer of the idle graph.
    pub fn active_window_aux_animations(&self) -> Vec<String> {
        self.animator
            .sub_layer_ids()
            .into_iter()
            .filter(|&id| {
                self.animator
                    .state_name_of_layer(id)
                    .is_some_and(|s| s.eq_ignore_ascii_case("actions"))
            })
            .filter_map(|id| self.animator.layer(id))
            .flat_map(|layer| layer.get_live_anim_nodes().iter())
            .filter(|node| node.is_active())
            .map(|node| self.animator.node_anim_name(node))
            .collect()
    }
    /// Supply the actual admitted single-player zombie attack reaction, after
    /// the caller resolves injury/defense and the original behind test.
    /// Repeated attacks update attackedBy and hitReaction as Java does; do not
    /// restart clips, create artificial delays, or discard queued contacts.
    pub fn request_hit_reaction(
        &mut self,
        attacker: usize,
        reaction: PlayerHitReaction,
        from_behind: bool,
    ) -> Result<(), String> {
        if self.player.in_vehicle {
            return Err(not_ported("zombie hit reaction of a driving player"));
        }
        // setHitReaction only sets the variable; each action state's own to_hitreaction transition decides when (an
        // exercise, a get up, an open window: at once; a climb: after it)
        let reaction = if self.state.death_drag_down {
            PlayerHitReaction::EndDeath
        } else {
            reaction
        };
        // AddRandomDamageFromZombie: setVariable("hitpvp", false)
        self.state.blast_reaction = false;
        self.state.hit_reaction = Some(HitReactionRequest {
            attacker,
            reaction,
            from_behind,
        });
        // Cancel pending, not yet entered, timed adjacent operations. Their
        // scene owner must cancel the associated job before further mutation.
        // An entered one keeps its parameters until its state is left.
        if self.state.ai != AiState::ClimbFence {
            self.state.fence = None;
        }
        if self.state.ai != AiState::ClimbWall {
            self.state.wall_climb = None;
        }
        if !self.state.ai.is_rope() {
            self.state.rope = None;
            self.state.rope_exit = None;
        }
        if !self.state.ai.is_window() {
            self.state.window = None;
        }
        self.state.inventory_action = None;
        self.state.firearm_request = None;
        self.state.firearm_action = None;
        Ok(())
    }
    /// zombie.characters.IsoPlayer.hitConsequences of a blast whose device the player threw or placed, then
    /// CombatManager.processInstantExplosion. `critical`: the player's last hit was critical (`isCriticalHit`)
    pub fn request_blast_reaction(&mut self, critical: bool) {
        self.state.knocked_down = critical;
        let events = &mut self.player.action_context;
        if self.state.hit_reaction.is_some() || self.state.blast_reaction {
            events.report_event("washitpvpagain");
        }
        events.report_event("washitpvp");
        self.state.blast_reaction = true;
    }
    /// zombie.characters.IsoGameCharacter.attackFromWindowsLunge(zombie), from the hit on (the caller tested the squares
    /// and the zombie's hand): the player staggers or falls. `false` while the last lunge's timer runs.
    pub fn receive_window_lunge(
        &mut self,
        from_behind: bool,
        rand: &mut RandAbstract<Random>,
    ) -> bool {
        if self.state.lunge_fall_timer > 0.0 || self.player.in_vehicle {
            return false;
        }
        self.state.lunge_fall_timer = 200.0;
        self.player.aiming = false;
        let p = &self.player;
        let mut fall_chance = 30;
        fall_chance += p.moodles.get_moodle_level(MoodleType::Drunk) * 3;
        fall_chance += p.moodles.get_moodle_level(MoodleType::Endurance) * 3;
        fall_chance += p.moodles.get_moodle_level(MoodleType::HeavyLoad) * 5;
        fall_chance -= p.perk_level("Fitness") * 2;
        fall_chance -= p.perk_level("Nimble");
        let pain = p.body_damage.body_parts[7].get_additional_pain(true);
        if pain > 20.0 {
            fall_chance = (fall_chance as f32 + (pain - 20.0) / 10.0) as i32;
        }
        if p.has_trait("Clumsy") {
            fall_chance += 10;
        }
        if p.has_trait("Graceful") {
            fall_chance -= 10;
        }
        // the original tests VERY_UNDERWEIGHT twice
        if p.has_trait("Very Underweight") {
            fall_chance += 20;
        }
        if p.has_trait("Very Underweight") {
            fall_chance += 10;
        }
        if p.has_trait("Obese") {
            fall_chance -= 10;
        }
        if p.has_trait("Overweight") {
            fall_chance -= 5;
        }
        fall_chance = fall_chance.max(5);
        if self.state.bump_side.is_none() {
            self.state.bump_staggered = true;
        }
        self.state.bump_side = Some(BumpSide::Stagger);
        let fall = rand.next(100) < fall_chance;
        self.state.bump_done = false;
        self.state.bump_fall = fall;
        self.state.bump_fall_type = if from_behind {
            "pushedBehind"
        } else {
            "pushedFront"
        };
        self.player.action_context.report_event("wasBumped");
        true
    }
    /// BodyDamage.AddRandomDamageFromZombie: replace the admitted reaction
    /// with EndDeath after the original crowd threshold is resolved. The
    /// victim is alive until the animation Death event (or a fatal wound).
    pub fn request_zombie_drag_down(
        &mut self,
        attacker: usize,
        from_behind: bool,
    ) -> Result<(), String> {
        if !self
            .state
            .hit_reaction
            .is_some_and(|r| r.attacker == attacker)
            || self.player.on_floor
        {
            return Err("drag-down requires the admitted standing zombie contact".into());
        }
        self.state.death_drag_down = true;
        self.state.hit_reaction = Some(HitReactionRequest {
            attacker,
            reaction: PlayerHitReaction::EndDeath,
            from_behind,
        });
        Ok(())
    }
    /// EndDeath is latched until the player reaches the ground; later bites do not replace it.
    pub fn death_drag_down_active(&self) -> bool {
        self.state.death_drag_down && !self.player.on_floor
    }
    /// The rendered terminal ground pose is ready. Corpse creation and reanimation
    /// are owned by the scene and not represented by this controller.
    pub fn death_animation_complete(&self) -> bool {
        self.player.is_dead()
            && self.state.ai == AiState::OnGround
            && self.state.ground_anim_end == Some(true)
    }
    /// PlayerOnGroundState of the dead player: its first `execute` makes the corpse
    pub fn dead_on_ground(&self) -> bool {
        self.player.is_dead() && self.state.ai == AiState::OnGround
    }
    /// IsoGameCharacter.isDeathDragDown or isKilledByFall
    pub fn silent_death(&self) -> bool {
        self.state.death_drag_down || self.state.death_from_fall
    }
    /// IsoDeadBody(IsoGameCharacter): `angle` (getAnimAngleRadians), `fallOnFront`, `killedByFall`
    pub fn corpse_pose(&self) -> (f32, bool, bool) {
        let angle = self.animation_player.angle;
        (angle, self.state.fall_on_front, self.state.death_from_fall)
    }
    fn stop_fatal_input(&mut self) {
        self.state.inventory_action = None;
        self.state.firearm_request = None;
        self.state.firearm_action = None;
        self.player.timed_action_active = false;
        self.state.melee_request = None;
        self.state.stomp_request = None;
        self.state.shove_candidate = None;
        self.player.aiming = false;
    }
    pub fn hit_reaction_active(&self) -> bool {
        self.state.hit_reaction.is_some()
    }
    pub fn take_hit_reaction_contacts(&mut self) -> Vec<PlayerHitReactionContact> {
        std::mem::take(&mut self.state.hit_reaction_contacts)
    }
    pub fn set_melee_request(&mut self, request: Option<MeleeRequest>) {
        self.state.melee_request = request;
    }
    /// Supply a validated local ranged attack, consumed on the next input tick.
    pub fn set_firearm_aim_angle(&mut self, angle: f32) {
        self.state.firearm_aim_angle = angle;
    }
    /// An aimed attack can begin now: IsoPlayer.updateInternal2's conditions and those of the port's states.
    pub fn attack_ready(&self) -> bool {
        self.player.aiming
            && matches!(self.state.ai, AiState::Aim | AiState::Strafe)
            && self.state.melee_attack.is_none()
            && self.state.shove.is_none()
            && self.state.stomp.is_none()
            && self.state.inventory_action.is_none()
            && self.state.firearm_attack.is_none()
            && self.state.firearm_action.is_none()
            && self.state.window.is_none()
            && self.state.fence.is_none()
            && self.state.rope.is_none()
            && self.state.wall_climb.is_none()
            && !self.player.sneaking
            && !self.player.is_falling()
    }
    /// Set from the currently admitted weapon's original FireMode.
    /// Empty string for stock handgun, Single for a detachable rifle.
    pub fn set_firearm_mode(&mut self, mode: &'static str) {
        self.state.firearm_mode = mode;
    }
    pub fn set_firearm_request(&mut self, request: Option<FirearmRequest>) {
        self.state.firearm_request = request;
    }
    pub fn take_firearm_contacts(&mut self) -> Vec<FirearmContact> {
        std::mem::take(&mut self.state.firearm_contacts)
    }
    pub fn firearm_active(&self) -> bool {
        self.state.firearm_attack.is_some()
    }
    pub fn active_firearm_animations(&self) -> Vec<String> {
        self.animator
            .sub_layer_ids()
            .into_iter()
            .filter(|&id| {
                self.animator
                    .state_name_of_layer(id)
                    .is_some_and(|s| s.eq_ignore_ascii_case("ranged"))
            })
            .filter_map(|id| self.animator.layer(id))
            .flat_map(|layer| layer.get_live_anim_nodes().iter())
            .filter(|node| node.is_active())
            .map(|node| self.animator.node_anim_name(node))
            .collect()
    }
    /// Original Lua magazine and rack actions enter the ordinary actions child.
    pub fn request_firearm_action(&mut self, request: FirearmActionRequest) -> Result<(), String> {
        if matches!(
            request.kind,
            FirearmActionKind::LoadBullets | FirearmActionKind::UnloadBullets
        ) {
            return Err("loose rounds require request_magazine_action".into());
        }
        if !self.state.ranged_weapon
            || !matches!(
                (
                    self.state.equipment_weapon,
                    self.state.firearm_mode,
                    request.reload_type
                ),
                ("handgun", "", "handgun") | ("firearm", "Single", "boltaction")
            )
        {
            return Err("firearm action outside admitted detachable reload graph".into());
        }
        self.start_firearm_action(request, 0)
    }
    /// Original ISLoadBulletsInMagazine/ISUnloadBulletsFromMagazine.start.
    /// remaining is the owner-validated number of possible round mutations.
    pub fn request_magazine_action(
        &mut self,
        request: MagazineActionRequest,
    ) -> Result<(), String> {
        if request.remaining == 0 {
            return Err("magazine action has no rounds to transfer".into());
        }
        self.start_firearm_action(
            FirearmActionRequest {
                item: request.item,
                native_id: request.native_id,
                kind: match request.kind {
                    MagazineActionKind::Load => FirearmActionKind::LoadBullets,
                    MagazineActionKind::Unload => FirearmActionKind::UnloadBullets,
                },
                reload_type: "",
                reload_speed: request.reload_speed,
            },
            request.remaining,
        )
    }
    /// Refresh live capacity/ammunition availability after applying contacts.
    pub fn set_magazine_remaining(&mut self, remaining: u32) {
        if let Some(a) = self
            .state
            .firearm_action
            .as_mut()
            .filter(|a| a.magazine() && !a.finishing)
        {
            a.remaining = remaining;
        }
    }
    fn start_firearm_action(
        &mut self,
        request: FirearmActionRequest,
        remaining: u32,
    ) -> Result<(), String> {
        if self.player.is_dead()
            || self.player.is_falling()
            || self.player.on_floor
            || self.player.sneaking
            || self.player.in_vehicle
            || self.player.grappling
            || self.player.asleep
            || !matches!(
                self.state.ai,
                AiState::Idle | AiState::Aim | AiState::Strafe | AiState::Movement
            )
            || self.state.firearm_attack.is_some()
            || self.state.firearm_action.is_some()
            || self.state.melee_attack.is_some()
            || self.state.shove.is_some()
            || self.state.stomp.is_some()
            || self.state.inventory_action.is_some()
            || self.state.window.is_some()
            || self.state.fence.is_some()
            || self.state.rope.is_some()
            || self.state.wall_climb.is_some()
            || !request.reload_speed.is_finite()
            || request.reload_speed <= 0.0
        {
            return Err("firearm action outside admitted standing reload graph".into());
        }
        self.state.firearm_action = Some(FirearmAction {
            request,
            entered: false,
            contacted: false,
            finishing: false,
            remaining,
            load_time: 0.0,
        });
        Ok(())
    }
    pub fn take_firearm_action_contacts(&mut self) -> Vec<FirearmActionContact> {
        std::mem::take(&mut self.state.firearm_action_contacts)
    }
    pub fn firearm_action_active(&self) -> bool {
        self.state.firearm_action.is_some()
    }
    pub fn cancel_firearm_action(&mut self) {
        self.state.firearm_action = None;
    }
    pub fn take_melee_contacts(&mut self) -> Vec<MeleeContact> {
        std::mem::take(&mut self.state.melee_contacts)
    }
    pub fn melee_active(&self) -> bool {
        self.state.melee_attack.is_some()
    }
    pub fn shove_active(&self) -> bool {
        self.state.shove.is_some()
    }
    pub fn set_stomp_request(&mut self, target: Option<usize>) {
        self.state.stomp_request = target;
    }
    pub fn take_stomp_contacts(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.state.stomp_contacts)
    }
    pub fn stomp_active(&self) -> bool {
        self.state.stomp.is_some()
    }
    pub fn active_melee_animations(&self) -> Vec<String> {
        self.active_child_animations("melee")
    }
    /// The clips playing in the layer of the child state `state`.
    fn active_child_animations(&self, state: &str) -> Vec<String> {
        self.animator
            .sub_layer_ids()
            .into_iter()
            .filter(|&id| {
                self.animator
                    .state_name_of_layer(id)
                    .is_some_and(|s| s.eq_ignore_ascii_case(state))
            })
            .filter_map(|id| self.animator.layer(id))
            .flat_map(|layer| layer.get_live_anim_nodes().iter())
            .filter(|node| node.is_active())
            .map(|node| self.animator.node_anim_name(node))
            .collect()
    }
    pub fn set_shove_target(&mut self, target: Option<ShoveInitiationFacts>) {
        self.state.shove_candidate = target;
    }
    /// Each original AttackCollisionCheck event yields one contact request.
    pub fn take_shove_contacts(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.state.shove_contacts)
    }
    pub fn melee_delay(&self) -> f32 {
        self.state.melee_delay
    }
    /// The sounds the animation events asked for since the last call, in order.
    pub fn take_sound_cues(&mut self) -> Vec<super::player_sound_cues::SoundCue> {
        std::mem::take(&mut self.state.sound_cues.cues)
    }
    pub fn take_footsteps(&mut self) -> Vec<PlayerFootstep> {
        std::mem::take(&mut self.state.footsteps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::{
        characters::{
            player_runtime::{BareHandsIdentity, LocalPlayerSpawn},
            survivor_desc::SurvivorDesc,
        },
        core::skinnedmodel::visual::human_visual::HumanVisual,
    };

    #[test]
    fn momentum_uses_game_time_and_movement_not_world_velocity() {
        let mut p = test_player(&mut RandAbstract::new(Random::new(1)));
        let mut state = AnimState::default();
        p.player_moving = true;
        state.update_momentum(&p, 0.55);
        assert_eq!(state.momentum, 1.0);
        p.player_moving = false;
        state.update_momentum(&p, 0.25);
        assert_eq!(state.momentum, 0.0);
    }

    fn test_player(rand: &mut RandAbstract<Random>) -> LocalPlayer {
        let mut p = LocalPlayer::new(
            rand,
            LocalPlayerSpawn {
                x: 10,
                y: 20,
                z: 0,
                descriptor: Some(SurvivorDesc::default()),
                last_stand: false,
            },
            &mut 0,
            |r| BareHandsIdentity::create_plain(r, 7, None),
            |_, _| Ok(HumanVisual::default()),
            |_, _| Ok(()),
        )
        .unwrap();
        p.current_square = Some((10, 20, 0));
        p
    }

    #[test]
    fn player_hit_reaction_singleton_lifecycle_and_target_contacts() {
        let mut rand = RandAbstract::new(Random::new(42));
        let mut player = test_player(&mut rand);
        let mut state = AnimState::default();
        let mut ctx = ActionContext::new();
        player.aiming = true;
        player.timed_action_active = true;
        state.inventory_action = Some(("Loot", ""));
        state.hit_reaction = Some(HitReactionRequest {
            attacker: 41,
            reaction: PlayerHitReaction::Bite,
            from_behind: true,
        });
        assert!(state
            .get_variable(&player, "hashitreaction")
            .unwrap()
            .get_value_bool());
        assert!(state
            .get_variable(&player, "FromBehind")
            .unwrap()
            .get_value_bool());
        state.change_ai(&mut player, ai_state_for("hitreaction").unwrap());
        assert!(player.ignore_movement && !player.aiming && !player.timed_action_active);
        assert!(state.inventory_action.is_none());
        // Root changes do not exit and re-enter the Java singleton.
        state.change_ai(
            &mut player,
            ai_state_for("hitreaction-biteGeneric").unwrap(),
        );
        assert_eq!(state.hit_reaction.unwrap().attacker, 41);
        {
            let mut owner = Owner {
                player: &mut player,
                state: &mut state,
                ctx: &mut ctx,
                injury_severity: 2,
                attack_block_movements: true,
            };
            owner
                .on_anim_event(
                    0,
                    Some("hitreaction-biteGeneric"),
                    None,
                    &AnimEvent {
                        event_name: Some("PushAwayZombie".into()),
                        ..Default::default()
                    },
                    &mut rand,
                )
                .unwrap();
            // A later admitted attack changes attackedBy, not an already
            // emitted contact's target identity.
            owner.state.hit_reaction = Some(HitReactionRequest {
                attacker: 99,
                reaction: PlayerHitReaction::BiteDefended,
                from_behind: false,
            });
            owner
                .on_anim_event(
                    0,
                    Some("hitreaction-bite"),
                    None,
                    &AnimEvent {
                        event_name: Some("Defend".into()),
                        ..Default::default()
                    },
                    &mut rand,
                )
                .unwrap();
        }
        state.change_ai(&mut player, AiState::Idle);
        assert!(!player.ignore_movement && state.hit_reaction.is_none());
        assert_eq!(
            state
                .get_variable(&player, "hitreaction")
                .unwrap()
                .get_value_string()
                .as_deref(),
            Some("")
        );
        // Outgoing animation events after exit cannot emit another contact.
        let mut owner = Owner {
            player: &mut player,
            state: &mut state,
            ctx: &mut ctx,
            injury_severity: 2,
            attack_block_movements: true,
        };
        owner
            .on_anim_event(
                0,
                Some("hitreaction-bite"),
                None,
                &AnimEvent {
                    event_name: Some("PushAwayZombie".into()),
                    ..Default::default()
                },
                &mut rand,
            )
            .unwrap();
        assert_eq!(
            owner.state.hit_reaction_contacts,
            [
                PlayerHitReactionContact {
                    attacker: 41,
                    kind: PlayerHitReactionContactKind::PushAwayZombie
                },
                PlayerHitReactionContact {
                    attacker: 99,
                    kind: PlayerHitReactionContactKind::Defend
                },
            ]
        );
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_zombie_hit_reactions() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        use PlayerHitReaction::*;
        use PlayerHitReactionContactKind::*;
        for (reaction, behind, weapon, expected_clip, expected_contact) in [
            (Bite, false, "", "Bob_BiteReact_1Hand", PushAwayZombie),
            (Bite, true, "", "Bob_BiteReactBehind_1Hand", PushAwayZombie),
            (
                BiteLeft,
                false,
                "1handed",
                "Bob_BiteReact_1Hand_L",
                PushAwayZombie,
            ),
            (
                BiteRight,
                false,
                "1handed",
                "Bob_BiteReact_1Hand_R",
                PushAwayZombie,
            ),
            (Bite, false, "knife", "Bob_BiteReact_Bat", PushAwayZombie),
            (BiteDefended, false, "", "Bob_BiteDefend", Defend),
            (BiteDefended, false, "1handed", "Bob_BiteDefend", Defend),
            (
                CrawlerBite,
                false,
                "",
                "Bob_BiteCrawlerReact",
                PushAwayZombie,
            ),
            (
                CrawlerBiteLeft,
                false,
                "",
                "Bob_BiteCrawlerReact",
                PushAwayZombie,
            ),
            (
                CrawlerBiteRight,
                false,
                "",
                "Bob_BiteCrawlerReact",
                PushAwayZombie,
            ),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            // Raw attack/context inputs must still be rejected outside the
            // supported reaction slice; the gate is not a general bypass.
            let blocked_keys = LocalPlayerInput {
                attack_pressed: true,
                interact_pressed: true,
                ..Default::default()
            };
            assert!(c.validate_input(&blocked_keys, &rates).is_err());
            // Enter a real aimed movement state first; incoming bite must
            // preempt user input and eventually return control via the graph.
            let mut seen = Vec::new();
            let mut roots = Vec::new();
            let mut contacts = Vec::new();
            let mut recovered = false;
            let mut seen_block = false;
            for tick in 0..240 {
                if tick == 12 {
                    c.request_hit_reaction(37, reaction, behind).unwrap();
                    assert!(c.hit_reaction_active());
                    // begin_tick validates before the input-consuming stage.
                    assert!(c.validate_input(&blocked_keys, &rates).is_ok());
                }
                let active = c.hit_reaction_active();
                let input = LocalPlayerInput {
                    aim_button: true,
                    aim_vector: Vector2::new(1., 0.),
                    move_vector: Vector2::new(0., 1.),
                    melee_pressed: active,
                    attack_pressed: active,
                    interact_pressed: active,
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("{reaction:?} {weapon} begin {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{reaction:?} {weapon} finish {tick}: {e}"));
                roots.push(c.action_state().to_ascii_lowercase());
                if c.state.ai == AiState::HitReaction {
                    assert!(c.player.ignore_movement && !c.player.aiming);
                    assert!(!c.melee_active() && !c.shove_active() && !c.stomp_active());
                    seen_block = true;
                }
                seen.extend(c.active_root_animations());
                contacts.extend(c.take_hit_reaction_contacts());
                assert!(c.take_shove_contacts().is_empty());
                assert!(c.take_melee_contacts().is_empty());
                assert!(c.take_stomp_contacts().is_empty());
                if tick > 12 && !c.hit_reaction_active() {
                    assert!(!c.player.ignore_movement);
                    recovered = true;
                    break;
                }
            }
            assert!(
                seen_block && recovered,
                "{reaction:?} {weapon}: stuck at {}",
                c.action_state()
            );
            assert!(
                roots.iter().any(|s| s == "hitreaction"),
                "{reaction:?} {weapon}: missing original reaction entry: {roots:?}"
            );
            let expected_root =
                if matches!(reaction, CrawlerBite | CrawlerBiteLeft | CrawlerBiteRight) {
                    "hitreaction-crawlerbite"
                } else if weapon == "knife" {
                    "hitreaction-bitegeneric"
                } else {
                    "hitreaction-bite"
                };
            assert!(
                roots.iter().any(|s| s == expected_root),
                "{reaction:?} {weapon}: missing original {expected_root}: {roots:?}"
            );
            assert_eq!(roots.last().map(String::as_str), Some("idle"));
            assert!(c.validate_input(&blocked_keys, &rates).is_err());
            assert!(
                seen.iter().any(|s| s == expected_clip),
                "{reaction:?} {weapon}: missing {expected_clip}, clips={seen:?}"
            );
            assert_eq!(
                contacts,
                [PlayerHitReactionContact {
                    attacker: 37,
                    kind: expected_contact
                }],
                "{reaction:?} {weapon}"
            );
            // The next normal input tick should once again reach aiming.
            for _ in 0..8 {
                let d = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput {
                            aim_button: true,
                            aim_vector: Vector2::new(1., 0.),
                            ..Default::default()
                        },
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap();
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand).unwrap();
            }
            assert!(c.player.aiming, "{reaction:?}: input did not recover");
            assert!(c.take_hit_reaction_contacts().is_empty());
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_fatal_wound_and_drag_down() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        // A fatal health update with no recent bite, a fatal update during
        // a bite, and the crowd's EndDeath transition are distinct inputs.
        for mode in 0..3 {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            let mut roots = std::collections::BTreeSet::new();
            let mut clips = std::collections::BTreeSet::new();
            let mut saw_alive_end_death = false;
            for tick in 0..600 {
                if tick == 8 && mode != 0 {
                    c.request_hit_reaction(37, PlayerHitReaction::Bite, false)
                        .unwrap();
                }
                if tick == 12 {
                    if mode == 2 {
                        c.request_zombie_drag_down(37, false).unwrap();
                        assert!(c.death_drag_down_active());
                        assert!(!c.player.is_dead());
                        // BodyDamage.AddRandomDamageFromZombie preserves EndDeath.
                        c.request_hit_reaction(38, PlayerHitReaction::BiteRight, false)
                            .unwrap();
                        assert_eq!(
                            c.state.hit_reaction.unwrap().reaction,
                            PlayerHitReaction::EndDeath
                        );
                    } else {
                        c.player.body_damage.overall_body_health = 0.0;
                    }
                }
                let input = if tick >= 12 {
                    LocalPlayerInput {
                        move_vector: Vector2::new(1., 0.),
                        aim_button: true,
                        aim_vector: Vector2::new(0., 1.),
                        attack_pressed: true,
                        interact_pressed: true,
                        melee_pressed: true,
                        ..Default::default()
                    }
                } else {
                    LocalPlayerInput::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("fatal mode={mode} tick={tick} begin: {e}"));
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + d.x, p.y + d.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("fatal mode={mode} tick={tick} finish: {e}"));
                let state = c.action_state().to_ascii_lowercase();
                saw_alive_end_death |= state == "hitreaction-enddeath" && !c.player.is_dead();
                roots.insert(state);
                clips.extend(c.active_root_animations());
                if tick >= 12 {
                    assert!(c.take_melee_contacts().is_empty());
                    assert!(c.take_shove_contacts().is_empty());
                    assert!(c.take_stomp_contacts().is_empty());
                }
                if c.death_animation_complete() {
                    break;
                }
            }
            assert!(
                c.death_animation_complete(),
                "fatal mode={mode}: roots={roots:?}, clips={clips:?}"
            );
            assert!(c.player.on_floor && c.player.ignore_movement && c.player.block_movement);
            assert_eq!(c.player.base.health, 0.0);
            assert_eq!(c.player.body_damage.overall_body_health, 0.0);
            assert!(roots.contains("onground") && clips.contains("Zombie_Idle_FloorOnBack"));
            if mode == 2 {
                assert!(
                    saw_alive_end_death
                        && roots.contains("hitreaction-enddeath")
                        && clips.contains("Bob_EndDeath")
                );
                assert!(c.state.playing_death_sound);
                assert!(!c.death_drag_down_active());
            } else {
                assert!(roots.contains("falldown") && clips.contains("Zombie_Death"));
            }
        }
    }

    #[test]
    fn window_climb_centers_before_started_and_slides_after() {
        let mut p = test_player(&mut RandAbstract::new(Random::new(42)));
        let mut w = WindowAction::new((10, 20, 0), (10, 19, 0), AiState::ClimbWindow).unwrap();
        p.set_resolved_position(10.8, 20.4, 0.0, Some(w.span.start));
        p.next_x = 10.9;
        p.next_y = 20.3;
        let (current, next) = w.execute_climb(&mut p, 1.0, &[], None).unwrap();
        assert!((current[0] - 10.75).abs() < 0.00001);
        assert_eq!(next, [current[0], 20.3]);
        w.span.started = true;
        let (current, next) = w.execute_climb(&mut p, 1.0, &[], None).unwrap();
        assert!((current[1] - 20.35).abs() < 0.00001);
        assert_eq!(current, next);
    }

    /// BodyDamage.Update over ten minutes of game: naked in the frost the skin cools and the core follows, clothes slow
    /// it, and while the clock stands still nothing moves. (The numbers themselves: the oracles `body` and `playerday`.)
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_body_follows_the_clock() {
        use crate::zombie::characters::body_damage::thermoregulator::CORE;
        use crate::zombie::characters::clothing_wetness::WornCloth;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let after = |cold: Option<f32>, dressed: bool| {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            if dressed {
                c.player.worn.clothes.push(WornCloth {
                    clothing: true,
                    covered: Some((0..17).collect()),
                    insulation: 0.8,
                    windresistance: 0.8,
                    condition: 10,
                    condition_max: 10,
                    last_wetness_update: -1.0,
                    ..Default::default()
                });
            }
            let mut climate = ClimateManager::default();
            climate.climate_floats[FLOAT_TEMPERATURE].final_value = cold.unwrap_or(0.0);
            let climate = Rc::new(climate);
            let time = PlayerFrameTime {
                multiplier: 1.6,
                thirty_fps_multiplier: 1.0,
                real_seconds: 1.0 / 30.0,
                animation_delta: 1.0 / 30.0,
                delta_minutes_per_day: 1.0,
                world_seconds: 0.8,
            };
            for _ in 0..750 {
                c.set_body_facts(cold.map(|_| {
                    let game_time = GameTime {
                        fps_multiplier: 2.0,
                        ..Default::default()
                    };
                    BodyFacts::outdoors(game_time, 30.0, Rc::clone(&climate))
                }));
                c.update_body(time, Some(&mut rand), |_| Ok(())).unwrap();
            }
            let node = &c.player.body_damage.thermoregulator.as_ref().unwrap().nodes[&CORE];
            let hunger = c.player.stats.get(CharacterStat::Hunger);
            (node.skin_celcius, node.celcius, hunger)
        };
        let (still, naked, dressed) = (
            after(None, false),
            after(Some(-15.0), false),
            after(Some(-15.0), true),
        );
        assert_eq!(still, (33.0, 37.0, 0.0));
        assert!(
            naked.0 < 32.0 && naked.1 < 37.0 && naked.2 > 0.0,
            "{naked:?}"
        );
        assert!(dressed.0 > naked.0, "{dressed:?} against {naked:?}");
    }

    /// The rod's stages: `EventFishing` enters the state, each stage plays its clip, `FishingFinished` leaves it.
    #[test]
    #[ignore = "requires real game assets via PZ_ROOT"]
    fn real_player_asset_fishing() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
        let mut c = PlayerController::new(p, &assets).unwrap();
        let mut run = |c: &mut PlayerController, ticks: usize| {
            let mut clips = std::collections::BTreeSet::new();
            for _ in 0..ticks {
                let rates = MovementRateInputs::default();
                c.begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap();
                c.finish_tick(time, false, &mut rand).unwrap();
                clips.extend(c.active_root_animations());
            }
            clips
        };
        let text = |v: &str| SlotValue::String(Some(v.into()));
        run(&mut c, 5);
        let mut start = vec!["EventFishing".to_string()];
        let mut seen = std::collections::BTreeSet::new();
        for stage in [
            "Idle",
            "Cast",
            "Strike",
            "StrikeMedium",
            "StrikeHard",
            "PickUp",
        ] {
            c.request_exercise(ExerciseRequest {
                others: vec![
                    ("fishingstage".into(), text(stage)),
                    ("fishingx".into(), text("0.5")),
                    ("fishingy".into(), text("-0.5")),
                ],
                reported: std::mem::take(&mut start),
                ..Default::default()
            });
            let clips = run(&mut c, 20);
            assert_eq!(c.exercise_news().state, "fishing", "{stage}");
            println!("{stage}: {clips:?}");
            seen.extend(clips);
        }
        assert!(
            seen.iter().filter(|c| c.contains("Fish")).count() >= 4,
            "{seen:?}"
        );
        c.request_exercise(ExerciseRequest {
            others: vec![("fishingfinished".into(), SlotValue::Bool(true))],
            ..Default::default()
        });
        run(&mut c, 5);
        let news = c.exercise_news();
        assert_eq!(news.state, "idle");
        assert!(news.others.contains(&("fishingstage".into(), None)));
    }

    /// The four forcing states, driven as lua::force_open does: the way in, the struggle, the success, idle again.
    #[test]
    #[ignore = "requires real game assets via PZ_ROOT"]
    fn real_player_asset_force_open() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        for part in ["DoorLeft", "DoorRight", "GarageDoor", "Window"] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            let forcing = format!("bforceopen{}", part.to_lowercase());
            let outcome = format!("forceopen{}outcome", part.to_lowercase());
            let looped = format!("ForceOpen{part}AnimLooped");
            let tell = |c: &mut PlayerController, name: &str, v: SlotValue| {
                c.request_exercise(ExerciseRequest {
                    others: vec![(name.into(), v)],
                    ..Default::default()
                });
            };
            let text = |v: &str| SlotValue::String(Some(v.into()));
            let (mut states, mut clips, mut attempts, mut opened) = (vec![], vec![], 0, 0);
            for tick in 0..600 {
                if tick == 5 {
                    c.request_exercise(ExerciseRequest {
                        others: vec![(forcing.clone(), SlotValue::Bool(true))],
                        reported: vec![format!("EventForceOpen{part}")],
                        ..Default::default()
                    });
                }
                let rates = MovementRateInputs::default();
                c.begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap_or_else(|e| panic!("{part} {tick}: {e}"));
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{part} {tick}: {e}"));
                for clip in c.active_root_animations() {
                    if !clips.contains(&clip) {
                        clips.push(clip);
                    }
                }
                let news = c.exercise_news();
                if states.last() != Some(&news.state) {
                    states.push(news.state);
                }
                for (event, parameter) in news.events {
                    if event == looped && parameter == "start" {
                        tell(&mut c, &outcome, text("struggle"));
                    } else if event == "ForceOpenAttempt" {
                        attempts += 1;
                        if attempts == 2 {
                            tell(&mut c, &outcome, text("success"));
                        }
                    } else if event == format!("ForceOpen{part}Success") {
                        opened += 1;
                    } else if event == looped && parameter == "success" {
                        tell(&mut c, &forcing, SlotValue::Bool(false));
                    }
                }
            }
            println!("{part}: {states:?} {clips:?}");
            let state = format!("forceopen{}", part.to_lowercase());
            assert_eq!(states, ["idle", state.as_str(), "idle"]);
            assert_eq!((attempts, opened), (2, 1), "{part}");
            assert_eq!(clips.iter().filter(|c| c.contains("Crowbar")).count(), 3);
        }
    }

    /// A chair from the three sides: the body goes to where its clip starts, sits, is drawn at the seat's height, and a
    /// movement key makes it stand up.
    #[test]
    #[ignore = "requires real game assets via PZ_ROOT"]
    fn real_player_asset_sit_on_furniture() {
        use crate::zombie::characters::exercise::{ExerciseRequest, Seat};
        use crate::zombie::iso::iso_directions::IsoDirections;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        for (i, side) in ["Front", "Left", "Right"].into_iter().enumerate() {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            let steps = c.exercise_news().seat_steps.expect("the clips' steps");
            assert!(steps[i][0].hypot(steps[i][1]) > 0.1, "{side}: {steps:?}");
            let (mut states, mut top, mut moved) = (vec![], 0.0f32, [0.0f32; 2]);
            for tick in 0..260 {
                if tick == 5 {
                    c.request_exercise(ExerciseRequest {
                        others: vec![(
                            "sitonfurnituredirection".into(),
                            SlotValue::String(Some(side.into())),
                        )],
                        reported: vec!["EventSitOnFurniture".into()],
                        seat: Some(Seat {
                            square: (10, 20, 0),
                            at: Some([10.4, 20.6]),
                            direction: IsoDirections::S,
                            height: 0.2,
                            material: "Wood".into(),
                        }),
                        ..Default::default()
                    });
                }
                let input = LocalPlayerInput {
                    move_vector: Vector2::new(0.0, if tick >= 150 { 1.0 } else { 0.0 }),
                    ..Default::default()
                };
                let step = c
                    .begin_tick(input, &MovementRateInputs::default(), time)
                    .unwrap_or_else(|e| panic!("{side} {tick}: {e}"));
                if tick < 150 {
                    moved[0] += step.x;
                    moved[1] += step.y;
                }
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{side} {tick}: {e}"));
                let news = c.exercise_news();
                if states.last() != Some(&news.state) {
                    states.push(news.state);
                }
                if c.is_sitting_on_furniture() {
                    top = top.max(c.drawn_height());
                }
                if tick == 149 {
                    assert!(c.is_sitting_on_furniture(), "{side}");
                    assert_eq!(c.drawn_height(), 0.2, "{side}");
                    let clips = c.active_root_animations();
                    assert_eq!(clips, ["Bob_SatChair"], "{side}");
                }
            }
            println!("{side}: {states:?} {steps:?} moved {moved:?}");
            assert_eq!(states[..3], ["idle", "sitonfurniture", "getup"], "{side}");
            assert_eq!(top, 0.2);
            assert!(!c.is_sitting_on_furniture() && c.take_left_seat().is_some());
            assert_eq!(c.drawn_height(), 0.0);
        }
    }

    /// Every exercise of the fitness window: the state is entered by its event, its clip loops and tells so, and the
    /// character is idle again once the action sets FitnessFinished.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_exercises() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
        let mut c = PlayerController::new(p, &assets).unwrap();
        let mut step = |c: &mut PlayerController| {
            let rates = MovementRateInputs::default();
            c.begin_tick(LocalPlayerInput::default(), &rates, time)
                .unwrap();
            c.finish_tick(time, false, &mut rand).unwrap();
        };
        let text = |v: &str| Some(SlotValue::String(Some(v.into())));
        for exercise in [
            "squats",
            "pushups",
            "situp",
            "burpees",
            "barbellcurl",
            "dumbbellpress",
            "bicepscurl",
        ] {
            step(&mut c);
            assert_eq!(c.exercise_news().state, "idle");
            c.request_exercise(ExerciseRequest {
                set: vec![
                    ("ExerciseType", text(exercise)),
                    ("FitnessSpeed", Some(SlotValue::Float(1.0))),
                ],
                start: true,
                ..Default::default()
            });
            let (mut loops, mut clips) = (0, std::collections::BTreeSet::new());
            for _ in 0..450 {
                step(&mut c);
                clips.extend(c.active_root_animations());
                let news = c.exercise_news();
                let looped = news.events.iter().filter(|e| e.0 == "ActiveAnimLooped");
                loops += looped.count();
            }
            println!("{exercise}: {loops} {clips:?}");
            assert!(
                loops >= 3 && c.player.ignore_movement,
                "{exercise}: {loops}"
            );
            assert_eq!(c.exercise_news().state, "fitness");
            c.request_exercise(ExerciseRequest {
                set: vec![
                    ("FitnessFinished", text("true")),
                    ("ExerciseEnded", Some(SlotValue::Bool(true))),
                ],
                start: false,
                ..Default::default()
            });
            for _ in 0..5 {
                step(&mut c);
            }
            assert_eq!(c.exercise_news().state, "idle", "{exercise}");
            assert!(!c.player.ignore_movement);
        }
    }

    /// Every timed action's animation of the installed game: what the session's Lua sets must play a clip of the
    /// `actions` state over the body, tell the action its events, and stop with the action.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_timed_actions() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let root = std::path::Path::new(&root);
        let fs = ZomboidFileSystem::init(root).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        // every node that asks for a PerformingAction and for plain values only, with what it asks for
        let mut nodes = Vec::new();
        for file in std::fs::read_dir(root.join("media/AnimSets/player/actions")).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let field = |part: &str, tag: &str| {
                let v = part.split(&format!("<{tag}>")).nth(1)?;
                Some(v.split("</").next()?.trim().to_string())
            };
            let conditions: Option<Vec<_>> = text
                .split("<m_Conditions")
                .skip(1)
                .map(|c| {
                    let name = field(c, "m_Name")?.to_ascii_lowercase();
                    let value = field(c, "m_Value");
                    match field(c, "m_Type")?.as_str() {
                        "STRING" => Some((name, SlotValue::String(value))),
                        "BOOL" => Some((name, SlotValue::Bool(value? == "true"))),
                        _ => None,
                    }
                })
                .collect();
            let wanted = conditions.unwrap_or_default();
            if field(&text, "m_AnimName").is_some_and(|n| !n.is_empty())
                && wanted.iter().any(|c| c.0 == "performingaction")
            {
                nodes.push((path.file_stem().unwrap().to_owned(), wanted));
            }
        }
        assert!(nodes.len() > 100, "{}", nodes.len());
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
        let mut c = PlayerController::new(p, &assets).unwrap();
        let mut step = |c: &mut PlayerController| {
            let rates = MovementRateInputs::default();
            c.begin_tick(LocalPlayerInput::default(), &rates, time)
                .unwrap();
            c.finish_tick(time, false, &mut rand).unwrap();
        };
        let (mut still, mut events, mut clips) = (Vec::new(), 0, 0);
        for (node, wanted) in &nodes {
            let on = ("isperforminganaction".to_string(), SlotValue::Bool(true));
            let mut others = wanted.clone();
            others.push(on);
            c.request_exercise(ExerciseRequest {
                others: others.clone(),
                ..Default::default()
            });
            let mut played = std::collections::BTreeSet::new();
            for _ in 0..60 {
                step(&mut c);
                played.extend(c.active_window_aux_animations());
                events += c.exercise_news().events.len();
            }
            clips += played.len();
            if played.is_empty() {
                still.push((node, wanted));
            }
            // BaseAction.stopTimedActionAnim: every variable is cleared
            for (_, value) in &mut others {
                *value = match value {
                    SlotValue::Bool(_) => SlotValue::Bool(false),
                    _ => SlotValue::String(Some(String::new())),
                };
            }
            c.request_exercise(ExerciseRequest {
                others,
                ..Default::default()
            });
            for _ in 0..30 {
                step(&mut c);
            }
            assert!(
                c.active_window_aux_animations().is_empty(),
                "{node:?} never ends"
            );
            assert_eq!(c.exercise_news().state, "idle", "{node:?}");
        }
        println!(
            "{} nodes, {clips} clips, {events} events; still: {still:#?}",
            nodes.len()
        );
        assert!(events > 0 && still.is_empty(), "{still:?}");
    }

    /// The session's ISRackFirearm, ISInsertMagazine and ISEjectMagazine with every reload type of the game: the events
    /// their Lua waits for arrive, standing and aiming.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_session_reloads() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let text = |v: &str| SlotValue::String(Some(v.into()));
        let mut rand = RandAbstract::new(Random::new(42));
        let mut missing = Vec::new();
        for (reload, flag, wanted) in [
            ("handgun", "isracking", ["rackBullet", "rackingFinished"]),
            ("shotgun", "isracking", ["rackBullet", "rackingFinished"]),
            ("boltaction", "isracking", ["rackBullet", "rackingFinished"]),
            (
                "boltactionnomag",
                "isracking",
                ["rackBullet", "rackingFinished"],
            ),
            (
                "leveraction",
                "isracking",
                ["rackBullet", "rackingFinished"],
            ),
            ("handgun", "isloading", ["loadFinished"; 2]),
            ("handgun", "isunloading", ["unloadFinished"; 2]),
            ("boltaction", "isloading", ["loadFinished"; 2]),
            ("boltaction", "isunloading", ["unloadFinished"; 2]),
            ("shotgun", "isloading", ["loadFinished"; 2]),
            ("revolver", "isloading", ["loadFinished"; 2]),
            ("doublebarrelshotgun", "isloading", ["loadFinished"; 2]),
        ] {
            for aim in [false, true] {
                let mut p = test_player(&mut rand);
                p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
                let mut c = PlayerController::new(p, &assets).unwrap();
                c.request_exercise(ExerciseRequest {
                    others: vec![
                        ("isperforminganaction".into(), SlotValue::Bool(true)),
                        ("performingaction".into(), text("Reload")),
                        ("weaponreloadtype".into(), text(reload)),
                        ("rackaiming".into(), SlotValue::Bool(aim)),
                        ("reloadspeed".into(), SlotValue::Float(1.0)),
                        (flag.into(), SlotValue::Bool(true)),
                    ],
                    ..Default::default()
                });
                let mut events = Vec::new();
                for _ in 0..150 {
                    let rates = MovementRateInputs::default();
                    let input = LocalPlayerInput {
                        aim_vector: Vector2::new(if aim { 1.0 } else { 0.0 }, 0.0),
                        aim_button: aim,
                        ..Default::default()
                    };
                    c.begin_tick(input, &rates, time).unwrap();
                    c.finish_tick(time, false, &mut rand).unwrap();
                    events.extend(c.exercise_news().events.into_iter().map(|e| e.0));
                }
                if wanted.iter().any(|w| !events.iter().any(|e| e == w)) {
                    missing.push((reload, flag, aim, events));
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }

    /// A fight with everything a player can do in it, at random: the controller must never give an error, because the
    /// client stops the player for good on one (the original ignores an animation event no state listens to).
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_fight_never_stops() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let text = |v: &str| Some(SlotValue::String(Some(v.into())));
        let mut errors = std::collections::BTreeMap::<String, (usize, u64, usize)>::new();
        let mut states = std::collections::BTreeMap::<String, usize>::new();
        for seed in 0..120u64 {
            let mut dice = RandAbstract::new(Random::new(1000 + seed as i64));
            let mut rand = RandAbstract::new(Random::new(seed as i64));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            let mut input = LocalPlayerInput::default();
            let mut exercising = 0;
            let mut vault = false;
            // a third of the players die of their wounds halfway, whatever they are doing
            let die_at = if seed % 3 == 0 { 600 } else { usize::MAX };
            for tick in 0..900usize {
                if dice.next(25) == 0 {
                    let mut way = || dice.next(3) as f32 - 1.0;
                    input.move_vector = Vector2::new(way(), way());
                    input.move_vector.normalize();
                    input.run_button = dice.next(3) == 0;
                    input.sprint_button = dice.next(6) == 0;
                    input.crouch_button = dice.next(8) == 0;
                    input.aim_button = dice.next(2) == 0;
                    let a = dice.next(628) as f32 / 100.0;
                    input.aim_vector = Vector2::new(a.cos(), a.sin());
                }
                if dice.next(60) == 0 && c.state.melee_attack.is_none() {
                    c.state.equipment_weapon =
                        ["", "1handed", "2handed", "knife", "handgun", "firearm"]
                            [dice.next(6) as usize];
                }
                let floor_target = (dice.next(3) == 0).then_some(7);
                if dice.next(12) == 0 {
                    c.set_melee_request(Some(MeleeRequest {
                        floor_target,
                        item: 7,
                        native_id: 123,
                        base_speed: 1.0,
                        skill: 0,
                        speed_multiplier: 1.0,
                        critical_chance: [None, Some(0.0), Some(100.0)][dice.next(3) as usize],
                        overhead: false,
                    }));
                }
                input.melee_pressed = dice.next(15) == 0;
                if input.melee_pressed && dice.next(3) == 0 {
                    c.set_stomp_request(Some(3));
                }
                if dice.next(80) == 0 {
                    use PlayerHitReaction as R;
                    let kinds = [
                        R::Bite,
                        R::BiteLeft,
                        R::BiteRight,
                        R::BiteDefended,
                        R::CrawlerBite,
                        R::CrawlerBiteLeft,
                        R::CrawlerBiteRight,
                    ];
                    let from_behind = dice.next(3) == 0;
                    let _ = c.request_hit_reaction(1, kinds[dice.next(7) as usize], from_behind);
                }
                if dice.next(150) == 0 {
                    let actions = [
                        "Eat",
                        "Drink",
                        "TakePills",
                        "WearClothing",
                        "EquipItem",
                        "Loot",
                        "Bandage",
                        "Craft",
                        "Reading",
                        "Smoke",
                        "AttachItem",
                    ];
                    c.set_inventory_action(Some((actions[dice.next(11) as usize], "Jacket")));
                } else if dice.next(60) == 0 {
                    c.set_inventory_action(None);
                }
                if dice.next(40) == 0 {
                    let names = ["Eat", "Loot", "Read", "Bandage", "WearClothing", "Craft"];
                    let name = names[dice.next(6) as usize].to_string();
                    c.request_exercise(ExerciseRequest {
                        others: vec![
                            (
                                "isperforminganaction".into(),
                                SlotValue::Bool(dice.next(2) == 0),
                            ),
                            ("performingaction".into(), SlotValue::String(Some(name))),
                        ],
                        ..Default::default()
                    });
                }
                if dice.next(80) == 0 {
                    let event = ["EventSitOnGround", "EventEmote"][dice.next(2) as usize];
                    let emote = ["shout", "wavehi", "surrender"][dice.next(3) as usize];
                    c.request_exercise(ExerciseRequest {
                        others: vec![
                            ("emote".into(), SlotValue::String(Some(emote.into()))),
                            ("emoteplaying".into(), SlotValue::Bool(true)),
                        ],
                        reported: vec![event.into()],
                        ..Default::default()
                    });
                }
                if dice.next(200) == 0 {
                    let _ = c.receive_window_lunge(dice.next(2) == 0, &mut rand);
                }
                // traversals start as in the client, from a standstill or a run; the way there is the scene's
                if let (Some(at), 0) = (c.player.current_square, dice.next(40)) {
                    let to = (at.0, at.1 - 1, at.2);
                    let _ = match dice.next(5) {
                        0 => c.request_low_fence_climb(at, to),
                        1 => c.request_window_toggle(at, to, dice.next(2) == 0),
                        2 | 4 => c.request_open_window_climb(at, to),
                        3 => c.request_window_smash(at, to),
                        _ => Ok(()),
                    };
                    vault = true;
                }
                let _ = c.take_window_mutation();
                if tick == die_at {
                    c.player.base.health = 0.0;
                    c.player.body_damage.overall_body_health = 0.0;
                }
                if exercising == 0 && dice.next(200) == 0 {
                    let kinds = [
                        "squats",
                        "pushups",
                        "situp",
                        "burpees",
                        "barbellcurl",
                        "dumbbellpress",
                        "bicepscurl",
                    ];
                    c.request_exercise(ExerciseRequest {
                        set: vec![
                            ("ExerciseType", text(kinds[dice.next(7) as usize])),
                            ("FitnessSpeed", Some(SlotValue::Float(1.0))),
                            ("FitnessStruggle", Some(SlotValue::Bool(dice.next(2) == 0))),
                        ],
                        start: true,
                        ..Default::default()
                    });
                    exercising = 60 + dice.next(120);
                } else if exercising > 0 {
                    exercising -= 1;
                    if exercising == 0 {
                        c.request_exercise(ExerciseRequest {
                            set: vec![
                                ("FitnessFinished", text("true")),
                                ("ExerciseEnded", Some(SlotValue::Bool(true))),
                            ],
                            start: false,
                            ..Default::default()
                        });
                    }
                }
                let contact = (dice.next(20) == 0).then(|| {
                    let m = &c.player.base.moving;
                    CharacterContact {
                        id: dice.next(5) as u64,
                        x: m.x + 0.2,
                        y: m.y + 0.1,
                        from_behind: dice.next(2) == 0,
                        npc_player: false,
                        reanimated_grapple_only: false,
                        recent_bump: dice.next(2) == 0,
                    }
                });
                if dice.next(400) == 0 {
                    let drunk = dice.next(2) as f32 * 90.0;
                    c.player.stats.set(CharacterStat::Intoxication, drunk);
                }
                c.set_climb_zombies(
                    c.climb_window_squares()
                        .filter(|_| dice.next(30) == 0)
                        .map(|(a, b)| ClimbZombie {
                            square: [a, b][dice.next(2) as usize],
                            attack_success: dice.next(2) == 0,
                        })
                        .into_iter()
                        .collect(),
                );
                let tree = dice.next(30) == 0;
                let wall = (dice.next(15) == 0).then(|| WallContact {
                    north: true,
                    south: true,
                    east: true,
                    west: true,
                    wall_type: 15,
                    ..Default::default()
                });
                let rates = MovementRateInputs {
                    in_trees: tree,
                    in_trees_no_bush: tree,
                    ..Default::default()
                };
                let ticked = c
                    .begin_tick_with_contacts(
                        input,
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                        |_, root| Ok((root, contact.into_iter().collect())),
                    )
                    .and_then(|(d, _)| {
                        if let (true, Some(at)) =
                            (std::mem::take(&mut vault), c.player.current_square)
                        {
                            c.request_auto_vault(at, (at.0, at.1 - 1, at.2))?;
                        }
                        c.apply_wall_contact(wall.unwrap_or_default())?;
                        let m = &c.player.base.moving;
                        let (x, y) = (m.x + d.x, m.y + d.y);
                        c.player.set_resolved_position(
                            x,
                            y,
                            0.0,
                            Some((x.floor() as i32, y.floor() as i32, 0)),
                        );
                        c.finish_tick(time, false, &mut rand)
                    });
                if let Err(e) = ticked {
                    let e = match (e.find(" tracks="), e.find("]: ")) {
                        (Some(a), Some(b)) => {
                            format!("{}{}", &e[..a], &e[e.rfind("]: ").unwrap_or(b) + 1..])
                        }
                        _ => e,
                    };
                    errors.entry(e).or_insert((0, seed, tick)).0 += 1;
                    break;
                }
                *states.entry(c.action_state()).or_default() += 1;
            }
        }
        println!("states {states:?}");
        for (e, (n, seed, tick)) in &errors {
            println!("{n} x (seed {seed}, tick {tick}) {e}");
        }
        assert!(
            errors.is_empty(),
            "{} kinds of error stop the player",
            errors.len()
        );
    }

    /// Sitting on the ground, eating there, getting up, and every gesture of the emote menu.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_sitting_and_emotes() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
        let mut c = PlayerController::new(p, &assets).unwrap();
        // the states and clips of `ticks` steps, and what the session was told
        let mut run = |c: &mut PlayerController, ticks: usize, walk: bool| {
            let (mut states, mut clips) = (Vec::<String>::new(), Vec::<String>::new());
            let mut news = crate::zombie::characters::exercise::ExerciseNews::default();
            for _ in 0..ticks {
                let input = LocalPlayerInput {
                    move_vector: Vector2::new(if walk { 1.0 } else { 0.0 }, 0.0),
                    ..Default::default()
                };
                let d = c
                    .begin_tick(input, &MovementRateInputs::default(), time)
                    .unwrap();
                let m = &c.player.base.moving;
                let (x, y) = (m.x + d.x, m.y + d.y);
                let at = Some((x.floor() as i32, y.floor() as i32, 0));
                c.player.set_resolved_position(x, y, 0.0, at);
                c.finish_tick(time, false, &mut rand).unwrap();
                let state = c.action_state();
                if states.last() != Some(&state) {
                    states.push(state);
                }
                for track in c.animator.tracks() {
                    if !clips.contains(&track.name) {
                        clips.push(track.name.clone());
                    }
                }
                let n = c.exercise_news();
                news.stop_actions |= n.stop_actions;
                news.others.extend(n.others);
            }
            (states, clips, news)
        };
        let text = |v: &str| SlotValue::String(Some(v.to_string()));
        let on = Some(SlotValue::Bool(true));
        run(&mut c, 10, false);
        // the states without a port are not entered: the player goes on
        c.request_exercise(ExerciseRequest {
            reported: vec!["EventGetOnBed".into()],
            ..Default::default()
        });
        assert_eq!(run(&mut c, 5, false).0, ["idle"]);
        c.request_exercise(ExerciseRequest {
            others: vec![("petanimal".into(), SlotValue::Bool(true))],
            ..Default::default()
        });
        assert_eq!(run(&mut c, 5, false).0, ["idle"]);
        c.request_exercise(ExerciseRequest {
            reported: vec!["EventSitOnGround".into()],
            ..Default::default()
        });
        let (states, clips, news) = run(&mut c, 120, false);
        assert_eq!(states, ["sitonground", "sitonground-sitting"]);
        assert!(clips.contains(&"Bob_SitGround_In".to_string()), "{clips:?}");
        assert!(news.others.contains(&("sitonground".into(), on.clone())));
        assert!(news.others.contains(&("sitgroundstarted".into(), on)));
        // an action on the ground does not get the player up
        let eat = |value: bool, name: &str| ExerciseRequest {
            others: vec![
                ("isperforminganaction".into(), SlotValue::Bool(value)),
                ("performingaction".into(), text(name)),
            ],
            ..Default::default()
        };
        c.request_exercise(eat(true, "Eat"));
        let (states, clips, _) = run(&mut c, 60, false);
        assert_eq!(states, ["sitonground-sitting"], "{clips:?}");
        c.request_exercise(eat(false, ""));
        run(&mut c, 30, false);
        // walking does, and drops the actions
        let (states, clips, news) = run(&mut c, 120, true);
        assert_eq!(states, ["getup", "movement"]);
        assert!(
            clips.iter().any(|c| c.starts_with("Bob_SitGround_Out")),
            "{clips:?}"
        );
        assert!(news.stop_actions && news.others.contains(&("sitonground".into(), None)));
        run(&mut c, 60, false);
        // the gestures: each has a clip of its own over the standing body, and ends alone but the looped ones
        for emote in [
            "insult",
            "stop",
            "surrender",
            "thumbsdown",
            "followme",
            "comehere",
            "yes",
            "no",
            "shrug",
            "undecided",
            "ceasefire",
            "signalok",
            "moveout",
            "freeze",
            "followbehind",
            "signalfire",
            "comefront",
            "saluteformal",
            "salutecasual",
            "shout",
            "wavehi",
            "wavehi02",
            "wavebye",
            "clap",
            "clap02",
            "thumbsup",
            "thankyou",
        ] {
            c.request_exercise(ExerciseRequest {
                others: vec![
                    ("emote".into(), text(emote)),
                    ("emoteplaying".into(), SlotValue::Bool(true)),
                ],
                reported: vec!["EventEmote".into()],
                ..Default::default()
            });
            let (states, clips, news) = run(&mut c, 240, false);
            assert_eq!(states, ["idle"], "{emote}");
            assert!(
                clips.iter().any(|c| !c.contains("Idle")),
                "{emote}: {clips:?}"
            );
            let ended = news.others.contains(&("emoteplaying".into(), None));
            let looped = matches!(emote, "surrender" | "clap" | "clap02");
            assert_eq!(ended, !looped, "{emote}");
            if looped {
                c.cancel_emote();
                let (_, _, news) = run(&mut c, 60, false);
                let ended = news.others.contains(&("emoteplaying".into(), None));
                assert!(ended, "{emote} cancelled");
            }
        }
    }

    /// Standing or sitting still for minutes, unarmed and with weapons: every fidget plays and ends.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_idle_fidgets() {
        use crate::zombie::characters::exercise::ExerciseRequest;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let mut rand = RandAbstract::new(Random::new(7));
        for (weapon, sit) in [
            ("", false),
            ("", true),
            ("1handed", false),
            ("firearm", true),
        ] {
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            c.state.equipment_weapon = weapon;
            if sit {
                c.request_exercise(ExerciseRequest {
                    reported: vec!["EventSitOnGround".into()],
                    ..Default::default()
                });
            }
            let (mut started, mut ended, mut clips) = (0, 0, std::collections::BTreeSet::new());
            for tick in 0..12000 {
                if tick % 400 == 399 {
                    // the wait of minutes, cut short
                    c.state.ext_update_count = 5000.0;
                }
                let was = c.state.ext;
                let rates = MovementRateInputs::default();
                c.begin_tick_with_rng_and_auto_drink(
                    LocalPlayerInput::default(),
                    &rates,
                    time,
                    &mut rand,
                    |_| Ok(()),
                )
                .unwrap();
                c.finish_tick(time, false, &mut rand).unwrap();
                started += usize::from(c.state.ext && !was);
                ended += usize::from(!c.state.ext && was);
                if c.state.ext {
                    let id = *c.animator.sub_layer_ids().last().unwrap();
                    let nodes = c.animator.layer(id).unwrap().get_live_anim_nodes().iter();
                    clips.extend(nodes.map(|n| c.animator.node_anim_name(n)));
                }
            }
            println!("{weapon:?} sitting={sit}: {started} started, {ended} ended, {clips:?}");
            assert!(started >= 5 && started - ended <= 1 && clips.len() >= 2);
        }
    }

    /// Climbing through a window: with nobody there the player lands on the other side; a zombie there pushes them back,
    /// one that bites makes them fall, and a drunk can fall alone. The clips are those of AnimSets/player/climbwindow.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_window_climb_outcomes() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let (start, end) = ((10, 20, 0), (10, 19, 0));
        let mut seen = std::collections::BTreeMap::<&str, usize>::new();
        // (zombie: its square and whether it bites; drunk; the outcomes that can come of it)
        for (zombie, drunk, outcomes) in [
            (None, false, &["success"][..]),
            (Some((end, false)), false, &["back", "fallback"][..]),
            (Some((end, true)), false, &["fallback"][..]),
            (Some((start, true)), false, &["fallfront"][..]),
            (None, true, &["success", "fallback", "fallfront"][..]),
        ] {
            for seed in 0..20 {
                let mut rand = RandAbstract::new(Random::new(seed));
                let mut p = test_player(&mut rand);
                p.set_resolved_position(10.5, 20.3, 0.0, Some(start));
                if drunk {
                    p.stats.set(CharacterStat::Intoxication, 100.0);
                }
                let mut c = PlayerController::new(p, &assets).unwrap();
                let (mut outcome, mut clips, mut climbed) = ("", Vec::new(), false);
                for tick in 0..400 {
                    if tick == 5 {
                        c.request_open_window_climb(start, end).unwrap();
                    }
                    c.set_climb_zombies(
                        zombie
                            .iter()
                            .map(|&(square, attack_success)| ClimbZombie {
                                square,
                                attack_success,
                            })
                            .collect(),
                    );
                    let (d, _) = c
                        .begin_tick_with_contacts(
                            LocalPlayerInput::default(),
                            &MovementRateInputs::default(),
                            time,
                            &mut rand,
                            |_| Ok(()),
                            |_, root| Ok((root, Vec::new())),
                        )
                        .unwrap();
                    let (mut x, mut y) =
                        (c.player.base.moving.x + d.x, c.player.base.moving.y + d.y);
                    if let Some((_, next)) = c.climb_movement_correction() {
                        (x, y) = (next[0], next[1]);
                    }
                    let at = Some((x.floor() as i32, y.floor() as i32, 0));
                    c.player.set_resolved_position(x, y, 0.0, at);
                    c.finish_tick(time, false, &mut rand).unwrap();
                    if c.action_state() == "climbwindow" {
                        climbed = true;
                        if let Some(w) = c.state.window {
                            outcome = w.climb_outcome();
                        }
                        for track in c.animator.tracks() {
                            if !clips.contains(&track.name) {
                                clips.push(track.name.clone());
                            }
                        }
                    }
                }
                assert!(climbed && outcomes.contains(&outcome), "{outcome}");
                *seen.entry(outcome).or_default() += 1;
                assert_eq!(c.action_state(), "idle", "{outcome} never ends");
                let clip = |name: &str| clips.iter().any(|c| c.eq_ignore_ascii_case(name));
                for (name, of) in [
                    ("Bob_ClimbWindowEnd", "success"),
                    ("Bob_ClimbWindowBack", "back"),
                    ("Bob_ClimbWindowBackFall", "fallback"),
                    ("Bob_ClimbWindowBackFall_GetUp", "fallback"),
                    ("Bob_ClimbWindowEnd_Fall", "fallfront"),
                    ("Bob_GetUp_Front", "fallfront"),
                ] {
                    assert_eq!(clip(name), of == outcome, "{name} in {outcome}: {clips:?}");
                }
                let other_side = matches!(outcome, "success" | "fallfront");
                // the window is the edge y = 20; a fall back can roll further than the start square
                let y = c.player.base.moving.y;
                assert_eq!(y < 20.0, other_side, "{outcome} ends at {y}");
            }
        }
        println!("{seen:?}");
        assert_eq!(seen.len(), 4, "{seen:?}");
    }

    /// A window without a floor behind it: the player climbs out and falls to the level below.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_window_fall() {
        use super::super::player_gravity::FallFloorInputs;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let (start, end) = ((10, 20, 1), (10, 19, 1));
        let mut rand = RandAbstract::new(Random::new(7));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.3, 1.0, Some(start));
        let mut c = PlayerController::new(p, &assets).unwrap();
        let (mut states, mut clips, mut landed) = (Vec::new(), Vec::new(), false);
        for tick in 0..400 {
            if tick == 5 {
                c.request_window_fall(start, end, false).unwrap();
            }
            let m = &c.player.base.moving;
            let floor = if m.y < 20.0 { 0.0 } else { 1.0 };
            let rates = MovementRateInputs {
                fall_floor: Some(FallFloorInputs {
                    height_above_floor: m.z - floor,
                    min_floor_z: 0,
                    natural_floor: false,
                }),
                ..Default::default()
            };
            let d = c
                .begin_tick_with_rng_and_auto_drink(
                    LocalPlayerInput::default(),
                    &rates,
                    time,
                    &mut rand,
                    |_| Ok(()),
                )
                .unwrap_or_else(|e| panic!("tick {tick}: {e}"));
            let m = &c.player.base.moving;
            let (mut x, mut y, z) = (m.x + d.x, m.y + d.y, m.z);
            if let Some((_, next)) = c.climb_movement_correction() {
                (x, y) = (next[0], next[1]);
            }
            let at = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
            c.player.set_resolved_position(x, y, z, Some(at));
            c.finish_tick(time, false, &mut rand)
                .unwrap_or_else(|e| panic!("tick {tick}: {e}"));
            landed |= c.take_landing_impact().is_some();
            for t in c.active_root_animations() {
                if !clips.contains(&t) {
                    clips.push(t);
                }
            }
            if states.last() != Some(&c.action_state()) {
                states.push(c.action_state());
            }
        }
        println!("{states:?} {clips:?}");
        assert_eq!(states[..3], ["idle", "climbwindow", "falling"]);
        assert_eq!(states.last().unwrap(), "idle");
        assert!(clips.iter().any(|c| c == "Bob_ClimbWindowEnd_Fall"));
        let m = &c.player.base.moving;
        assert!(landed && m.z == 0.0 && m.y < 20.0, "{} {}", m.y, m.z);
    }

    /// The torso twist left after aiming to a side and letting the aim key go, standing still. The expected numbers were
    /// printed by the original classes (tests/original_probe/LeftoverTwistProbe.java): up to 15 degrees the twist stays
    /// and is still applied to the spine, and the head past the vertical in Bob_Burpees then turns the spine around for
    /// some frames, in the original too (oracle case `exercisepose`).
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_leftover_twist() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        for (degrees, released) in [
            (5.0f32, 5.0f32),
            (10.0, 10.0),
            (15.0, 15.0),
            (20.0, 0.0),
            (40.0, 0.0),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            let a = c.animation_player.angle + degrees.to_radians();
            let aim = Vector2::new(a.cos(), a.sin());
            for (aim, twist) in [(Some(aim), degrees), (None, released)] {
                let input = LocalPlayerInput {
                    aim_vector: aim.unwrap_or_default(),
                    aim_button: aim.is_some(),
                    ..Default::default()
                };
                for _ in 0..60 {
                    c.begin_tick(input, &MovementRateInputs::default(), time)
                        .unwrap();
                    c.finish_tick(time, false, &mut rand).unwrap();
                }
                // the probe runs no action graph, whose turning state brings the body round while the aim is far off
                if aim.is_some() && degrees > 15.0 {
                    continue;
                }
                let now = c.animation_player.target_twist_angle.to_degrees();
                assert!((now - twist).abs() < 0.01, "{degrees} {aim:?}: {now}");
                assert_eq!(c.allows_twist(), twist != 0.0, "{degrees} {aim:?}");
            }
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_window_actions() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        let start = (10, 20, 0);
        let end = (10, 19, 0);
        p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
        p.base.set_forward_direction(0.0, -1.0).unwrap();
        let mut c = PlayerController::new(p, &assets).unwrap();
        let step =
            |c: &mut PlayerController, input: LocalPlayerInput, rand: &mut RandAbstract<Random>| {
                let delta = c.begin_tick(input, &rates, time).unwrap();
                let p = &c.player.base.moving;
                let (x, y) = if let Some((_, n)) = c.climb_movement_correction() {
                    (n[0], n[1])
                } else {
                    (p.x + delta.x, p.y + delta.y)
                };
                c.player.set_resolved_position(
                    x,
                    y,
                    0.0,
                    Some((x.floor() as i32, y.floor() as i32, 0)),
                );
                c.finish_tick(time, false, rand).unwrap();
            };
        step(&mut c, LocalPlayerInput::default(), &mut rand);
        for (open, start_clip, success_clip) in [
            (
                true,
                "Bob_WindowStruggle_Start",
                "Bob_WindowStruggleSuccess",
            ),
            (false, "Bob_WindowCloseStart", "Bob_WindowCloseSuccess"),
        ] {
            c.request_window_toggle(start, end, open).unwrap();
            let mut seen_start = false;
            let mut seen_success = false;
            let mut mutations = 0;
            for _ in 0..300 {
                step(&mut c, LocalPlayerInput::default(), &mut rand);
                assert_eq!(c.collision_ignore_span(), None);
                let active = c.active_root_animations();
                seen_start |= active.iter().any(|n| n == start_clip);
                seen_success |= active.iter().any(|n| n == success_clip);
                if let Some(mutation) = c.take_window_mutation() {
                    assert!(seen_success);
                    assert_eq!(mutation, (start, end, WindowMutation::Toggle { open }));
                    mutations += 1;
                }
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert!(seen_start && seen_success);
            assert_eq!(mutations, 1);
            assert!(!c.window_action_pending_or_active());
            assert_eq!(c.action_state().to_ascii_lowercase(), "idle");
            assert!(!c.player.ignore_movement);
        }
        // Cancel before the success event by pressing movement.
        c.request_window_toggle(start, end, true).unwrap();
        for _ in 0..60 {
            step(&mut c, LocalPlayerInput::default(), &mut rand);
            if c.action_state().eq_ignore_ascii_case("openwindow") {
                break;
            }
        }
        assert!(c.action_state().eq_ignore_ascii_case("openwindow"));
        step(
            &mut c,
            LocalPlayerInput {
                move_vector: Vector2::new(1.0, 0.0),
                ..Default::default()
            },
            &mut rand,
        );
        assert!(!c.window_action_pending_or_active());
        assert_eq!(c.take_window_mutation(), None);
        // Caller now supplies a validated already-open portal.
        c.request_open_window_climb(start, end).unwrap();
        let mut seen_start = false;
        let mut seen_end = false;
        let mut crossed = false;
        for _ in 0..300 {
            step(&mut c, LocalPlayerInput::default(), &mut rand);
            let active = c.active_root_animations();
            seen_start |= active.iter().any(|n| n == "Bob_ClimbWindowStart");
            seen_end |= active.iter().any(|n| n == "Bob_ClimbWindowEnd");
            crossed |= c.player.current_square == Some(end);
            if !c.window_action_pending_or_active() {
                break;
            }
        }
        assert!(seen_start && seen_end && crossed);
        assert!(!c.window_action_pending_or_active());
        assert_eq!(c.collision_ignore_span(), None);
        assert!(!c.player.ignore_movement);
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_counter_window_climb() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for distance in [2, 3] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            let start = (10, 20, 0);
            let opposite = (10, 19, 0);
            let landing = (10, 20 - distance, 0);
            p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
            p.base.set_forward_direction(0.0, -1.0).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            let step = |c: &mut PlayerController, rand: &mut RandAbstract<Random>| {
                let delta = c
                    .begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap();
                let p = &c.player.base.moving;
                let (x, y) = if let Some((_, n)) = c.climb_movement_correction() {
                    (n[0], n[1])
                } else {
                    (p.x + delta.x, p.y + delta.y)
                };
                c.player.set_resolved_position(
                    x,
                    y,
                    0.0,
                    Some((x.floor() as i32, y.floor() as i32, 0)),
                );
                c.finish_tick(time, false, rand).unwrap();
            };
            step(&mut c, &mut rand);
            assert!(c
                .request_window_counter_climb(start, opposite, (11, 18, 0), false)
                .is_err());
            c.request_window_counter_climb(start, opposite, landing, false)
                .unwrap();
            assert_eq!(c.collision_ignore_span(), None);
            let (mut start_seen, mut loop_seen, mut end_seen, mut landed) =
                (false, false, false, false);
            for _ in 0..600 {
                step(&mut c, &mut rand);
                let active = c.active_root_animations();
                start_seen |= active.iter().any(|n| n == "Bob_ClimbWindowStart");
                loop_seen |= active.iter().any(|n| n == "Bob_ClimbWindowObs_Loop");
                end_seen |= active.iter().any(|n| n == "Bob_ClimbWindowObs_End");
                landed |= c.player.current_square == Some(landing);
                if c.state.ai == AiState::ClimbWindow {
                    assert_eq!(c.collision_ignore_span(), Some((start, landing)));
                }
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert!(start_seen&&loop_seen&&end_seen&&landed,"counter distance {distance}: start={start_seen} loop={loop_seen} end={end_seen} landed={landed} position={:?}",c.player.current_square);
            assert!(!c.window_action_pending_or_active());
            assert_eq!(c.player.current_square, Some(landing));
            assert_eq!(c.collision_ignore_span(), None);
            assert!(!c.player.ignore_movement);
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_locked_window_actions() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let start = (10, 20, 0);
        let end = (10, 19, 0);
        for (permanent, exterior) in [(false, false), (true, true), (false, true)] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.xp.perk_list
                .retain(|(name, _)| name != "Strength" && name != "Fitness");
            p.xp.perk_list
                .extend([("Strength".into(), 10), ("Fitness".into(), 5)]);
            p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
            p.base.set_forward_direction(0.0, -1.0).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            let step = |c: &mut PlayerController, rand: &mut RandAbstract<Random>| {
                let delta = c
                    .begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap();
                let p = &c.player.base.moving;
                let (x, y) = (p.x + delta.x, p.y + delta.y);
                c.player.set_resolved_position(
                    x,
                    y,
                    0.0,
                    Some((x.floor() as i32, y.floor() as i32, 0)),
                );
                c.finish_tick(time, false, rand).unwrap();
            };
            step(&mut c, &mut rand);
            c.request_window_toggle_with_lock(start, end, true, true, permanent, exterior)
                .unwrap();
            let mut seen_struggle = false;
            let mut seen_fail = false;
            let mut seen_success = false;
            let mut exertions = 0;
            let mut mutation = None;
            for _ in 0..1200 {
                let before = c.player.stats.get(CharacterStat::Endurance);
                let was_opening = c.state.ai == AiState::OpenWindow;
                step(&mut c, &mut rand);
                let after = c.player.stats.get(CharacterStat::Endurance);
                if was_opening && after < before {
                    assert_eq!(after, before - 0.006);
                    exertions += 1;
                }
                assert_eq!(c.collision_ignore_span(), None);
                let active = c.active_root_animations();
                seen_struggle |= active.iter().any(|n| n == "Bob_WindowStruggleLoop");
                seen_fail |= active.iter().any(|n| n == "Bob_WindowStruggle_Fail");
                seen_success |= active.iter().any(|n| n == "Bob_WindowStruggleSuccess");
                if let Some((a, b, event)) = c.take_window_mutation() {
                    assert_eq!((a, b), (start, end));
                    assert!(mutation.replace(event).is_none(), "duplicate mutation");
                }
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert!(
                !c.window_action_pending_or_active(),
                "locked window never finished"
            );
            assert!(!c.player.ignore_movement);
            if permanent {
                assert!(seen_struggle && seen_fail);
                assert!(!seen_success);
                assert_eq!(exertions, 1);
                assert_eq!(mutation, None);
            } else if exterior {
                assert!(seen_struggle && exertions >= 1);
                match mutation {
                    Some(WindowMutation::Toggle { open: true }) => assert!(seen_success),
                    Some(WindowMutation::BreakLock) => assert!(!seen_success),
                    _ => panic!("locked exterior attempt never changed the object"),
                }
            } else {
                assert!(seen_success && !seen_struggle && !seen_fail);
                assert_eq!(exertions, 0);
                assert_eq!(mutation, Some(WindowMutation::Toggle { open: true }));
            }
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_smash_and_aux_window_actions() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let start = (10, 20, 0);
        let end = (10, 19, 0);
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
        p.base.set_forward_direction(0.0, -1.0).unwrap();
        let mut c = PlayerController::new(p, &assets).unwrap();
        let step =
            |c: &mut PlayerController, input: LocalPlayerInput, rand: &mut RandAbstract<Random>| {
                let delta = c.begin_tick(input, &rates, time).unwrap();
                let p = &c.player.base.moving;
                let (x, y) = if let Some((_, n)) = c.climb_movement_correction() {
                    (n[0], n[1])
                } else {
                    (p.x + delta.x, p.y + delta.y)
                };
                c.player.set_resolved_position(
                    x,
                    y,
                    0.0,
                    Some((x.floor() as i32, y.floor() as i32, 0)),
                );
                c.finish_tick(time, false, rand).unwrap();
            };
        step(&mut c, LocalPlayerInput::default(), &mut rand);
        c.request_window_smash_with_floor_glass(start, end, true)
            .unwrap();
        let mut saw_smash = false;
        let mut mutations = 0;
        for _ in 0..300 {
            step(&mut c, LocalPlayerInput::default(), &mut rand);
            saw_smash |= c
                .active_root_animations()
                .iter()
                .any(|n| n == "Bob_WindowSmash");
            assert_eq!(c.collision_ignore_span(), None);
            if let Some((a, b, event)) = c.take_window_mutation() {
                assert!(saw_smash);
                assert_eq!((a, b), (start, end));
                assert!(matches!(
                    event,
                    WindowMutation::Smash {
                        floor_glass: Some(0..=3)
                    }
                ));
                assert_eq!(
                    c.player
                        .body_damage
                        .body_parts
                        .iter()
                        .filter(|p| p.health < 100.0)
                        .count(),
                    1
                );
                mutations += 1;
            }
            if !c.window_action_pending_or_active() {
                break;
            }
        }
        assert!(saw_smash);
        assert_eq!(mutations, 1);
        assert!(!c.window_action_pending_or_active());
        assert!(!c.player.ignore_movement);
        // a car's window: one blow told, the player turned to the car, nothing of the map changed
        assert_eq!(c.car_blows(), 0);
        c.player.sneaking = true;
        c.request_car_window_smash((0.6, -0.8)).unwrap();
        for _ in 0..300 {
            step(&mut c, LocalPlayerInput::default(), &mut rand);
            assert!(c.take_window_mutation().is_none());
            if !c.window_action_pending_or_active() {
                break;
            }
        }
        assert_eq!(c.car_blows(), 1);
        assert!(!c.window_action_pending_or_active());
        let f = c.player.base.forward_direction;
        assert!(
            (f.x - 0.6).abs() < 0.01 && (f.y + 0.8).abs() < 0.01,
            "{f:?}"
        );
        c.player.sneaking = false;
        c.player.base.set_forward_direction(0.0, -1.0).unwrap();
        for (action, clip) in [
            (WindowAuxAction::RemoveGlass, "Bob_IdleLooting_Mid"),
            (WindowAuxAction::AddSheet, "Bob_IdleLooting_High"),
            (WindowAuxAction::RemoveSheet, "Bob_IdleLooting_High"),
            (
                WindowAuxAction::Barricade { plank_health: 1000 },
                "Bob_IdleHammering",
            ),
            (
                WindowAuxAction::Unbarricade {
                    crowbar: true,
                    high: false,
                },
                "Bob_IdleLeverOpenMid",
            ),
            (
                WindowAuxAction::Unbarricade {
                    crowbar: true,
                    high: true,
                },
                "Bob_IdleLeverOpenHigh",
            ),
            (
                WindowAuxAction::Unbarricade {
                    crowbar: false,
                    high: false,
                },
                "Bob_IdleLooting_High",
            ),
        ] {
            c.request_window_aux(start, end, action).unwrap();
            let mut saw_clip = false;
            let mut complete = 0;
            for _ in 0..350 {
                step(&mut c, LocalPlayerInput::default(), &mut rand);
                saw_clip |= c.active_window_aux_animations().iter().any(|n| n == clip);
                if let Some((a, b, mutation)) = c.take_window_mutation() {
                    assert_eq!((a, b), (start, end));
                    assert_eq!(mutation, action.mutation());
                    complete += 1;
                }
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert!(saw_clip, "missing original auxiliary clip {clip}");
            assert_eq!(complete, 1);
            assert!(!c.window_action_pending_or_active());
        }
        c.request_window_remove_glass(start, end).unwrap();
        for _ in 0..10 {
            step(&mut c, LocalPlayerInput::default(), &mut rand);
        }
        assert!(c.window_action_pending_or_active());
        c.cancel_window_action();
        step(&mut c, LocalPlayerInput::default(), &mut rand);
        assert_eq!(c.take_window_mutation(), None);
        assert!(!c.window_action_pending_or_active());

        // Recreate the clean actor for each traversal. The dirty branch's
        // first decision is an explicit seeded Rand.Next(2)==0.
        for glass in [false, true] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
            p.base.set_forward_direction(0.0, -1.0).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            step(&mut c, LocalPlayerInput::default(), &mut rand);
            let seed = (0..10000)
                .find(|&s| RandAbstract::new(Random::new(s)).next(2) == 0)
                .expect("scratch seed");
            rand = RandAbstract::new(Random::new(seed));
            c.request_window_climb_with_glass(start, end, glass)
                .unwrap();
            let mut saw_started = false;
            let mut crossed = false;
            for _ in 0..300 {
                step(&mut c, LocalPlayerInput::default(), &mut rand);
                saw_started |= c.state.window.is_some_and(|w| w.span.started);
                let damaged = c
                    .player
                    .body_damage
                    .body_parts
                    .iter()
                    .any(|p| p.health < 100.0);
                if !saw_started {
                    assert!(!damaged);
                }
                crossed |= c.player.current_square == Some(end);
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert!(crossed && saw_started);
            assert_eq!(
                c.player
                    .body_damage
                    .body_parts
                    .iter()
                    .any(|p| p.health < 100.0),
                glass
            );
        }
    }

    #[test]
    fn floor_glass_same_square_facing() {
        let mut p = test_player(&mut RandAbstract::new(Random::new(42)));
        let square = (10, 20, 0);
        p.set_resolved_position(10.5, 20.5, 0.0, Some(square));
        p.base.set_forward_iso_direction(IsoDirections::N).unwrap();
        face_floor_glass(&mut p, square).unwrap();
        assert_eq!(p.base.forward_iso_direction(), IsoDirections::E);
        assert_eq!(p.base.forward_direction.x, 1.0);
        assert_eq!(p.base.forward_direction.y, 0.0);
        p.set_resolved_position(10.25, 20.0, 0.0, Some(square));
        face_floor_glass(&mut p, square).unwrap();
        assert_eq!(p.base.forward_iso_direction(), IsoDirections::SE);
        assert!((p.base.forward_direction.x - 0.4472136).abs() < 1e-6);
        assert!((p.base.forward_direction.y - 0.8944272).abs() < 1e-6);
        assert!(LowFenceClimb::new(square, square).is_err());
        assert!(WindowAction::new(square, square, AiState::OpenWindow).is_err());
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_same_square_floor_glass_pickup() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let square = (10, 20, 0);
        for (x, y) in [(10.5, 20.5), (10.25, 20.25)] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(x, y, 0.0, Some(square));
            p.base.set_forward_iso_direction(IsoDirections::N).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            let step = |c: &mut PlayerController, rand: &mut RandAbstract<Random>| {
                let delta = c
                    .begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap();
                assert_eq!(c.collision_ignore_span(), None);
                assert_eq!(c.climb_movement_correction(), None);
                let p = &c.player.base.moving;
                let (x, y) = (p.x + delta.x, p.y + delta.y);
                assert_eq!((x.floor() as i32, y.floor() as i32, 0), square);
                c.player.set_resolved_position(x, y, 0.0, Some(square));
                c.finish_tick(time, false, rand).unwrap();
            };
            step(&mut c, &mut rand);
            assert!(c.request_low_fence_climb(square, square).is_err());
            assert!(c.request_window_toggle(square, square, true).is_err());
            c.request_floor_glass_pickup(square, square).unwrap();
            let mut saw_clip = false;
            let mut completed = 0;
            for _ in 0..350 {
                step(&mut c, &mut rand);
                saw_clip |= c
                    .active_window_aux_animations()
                    .iter()
                    .any(|n| n == "Bob_IdleLooting_Low");
                if let Some(pair) = c.take_floor_glass_pickup() {
                    assert_eq!(pair, (square, square));
                    assert!(saw_clip);
                    completed += 1;
                }
                assert_eq!(c.take_window_mutation(), None);
                if !c.window_action_pending_or_active() {
                    break;
                }
            }
            assert_eq!(completed, 1);
            assert!(saw_clip);
            assert!(!c.window_action_pending_or_active());
            assert_eq!(c.take_floor_glass_pickup(), None);
        }
    }

    #[test]
    fn low_fence_execute_clamps_transverse_and_slides_only_after_start() {
        let mut p = test_player(&mut RandAbstract::new(Random::new(42)));
        let mut f = LowFenceClimb::new((10, 20, 0), (10, 19, 0)).unwrap();
        p.set_resolved_position(10.99, 20.4, 0.0, Some(f.start));
        p.next_x = 11.1;
        p.next_y = 20.3;
        let (current, next) = f.execute(&mut p, 1.0).unwrap();
        assert_eq!(current, [10.95, 20.4]);
        assert_eq!(next, [10.95, 20.3]);
        f.started = true;
        let (current, next) = f.execute(&mut p, 1.0).unwrap();
        assert!((current[1] - 20.35).abs() < 0.00001);
        assert_eq!(current, next);
        p.set_resolved_position(10.5, 19.9, 0.0, Some(f.end));
        p.next_y = 19.8;
        let (current, next) = f.execute(&mut p, 1.0).unwrap();
        assert_eq!(current, [10.5, 19.9]);
        assert_eq!(next, [10.5, 19.8]);
        assert!(LowFenceClimb::new(f.start, (11, 21, 0)).is_err());
        assert!(LowFenceClimb::new(f.start, (10, 21, 1)).is_err());
    }

    /// Real original clips with a two-square clear test scene. The live
    /// scene bridge has independent collision/geometry tests.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_low_fence_climb() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for (dx, dy) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            let start = (10, 20, 0);
            let end = (start.0 + dx, start.1 + dy, 0);
            p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
            // Force a real right-angle facing wait before the zero-time action.
            p.base.set_forward_direction(-dy as f32, dx as f32).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            // As in DesktopPlayer::new, evaluate the initial idle pose before
            // a request can add a turning sublayer on the first animation frame.
            let root = c
                .begin_tick(LocalPlayerInput::default(), &rates, time)
                .unwrap();
            c.player
                .set_resolved_position(10.5 + root.x, 20.5 + root.y, 0.0, Some(start));
            c.finish_tick(time, false, &mut rand).unwrap();
            assert!(!c.active_root_animations().is_empty());
            c.request_low_fence_climb(start, end).unwrap();
            assert_eq!(c.collision_ignore_span(), None);
            let mut saw_wait = false;
            let mut saw_start = false;
            let mut saw_end = false;
            let mut saw_correction = false;
            let mut reached_end = false;
            for tick in 0..300 {
                let active = c.collision_ignore_span().is_some();
                let input = LocalPlayerInput {
                    // An active state ignores normal locomotion input.
                    move_vector: if active {
                        Vector2::new(1.0, 1.0)
                    } else {
                        Vector2::default()
                    },
                    ..Default::default()
                };
                let root = c.begin_tick(input, &rates, time).unwrap();
                let p = &c.player.base.moving;
                let (x, y) = if let Some((_current, next)) = c.climb_movement_correction() {
                    saw_correction = true;
                    assert_eq!(c.collision_ignore_span(), Some((start, end)));
                    (next[0], next[1])
                } else {
                    (p.x + root.x, p.y + root.y)
                };
                let square = (x.floor() as i32, y.floor() as i32, 0);
                c.player.set_resolved_position(x, y, 0.0, Some(square));
                reached_end |= square == end;
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("fence {dx},{dy} tick={tick}: {e}"));
                let names = c.active_root_animations();
                saw_start |= names.iter().any(|n| n == "Bob_VaultOver_Start");
                saw_end |= names.iter().any(|n| n == "Bob_VaultOver_End");
                saw_wait |= !saw_start
                    && c.fence_climb_pending_or_active()
                    && c.collision_ignore_span().is_none();
                if !c.fence_climb_pending_or_active() {
                    break;
                }
            }
            assert!(saw_wait && saw_start && saw_end && saw_correction && reached_end,
                "incomplete fence {dx},{dy}: wait={saw_wait} start={saw_start} end={saw_end} corrected={saw_correction} reached={reached_end}");
            assert!(!c.fence_climb_pending_or_active());
            assert!(!c.player.ignore_movement);
            assert_eq!(c.collision_ignore_span(), None);
            assert_eq!(c.action_state().to_ascii_lowercase(), "idle");
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_rope_traversal() {
        use super::super::player_gravity::FallFloorInputs;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let assets = PlayerLocomotionAssets::load(
            &ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap(),
        )
        .unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let bottom = (10, 20, 0);
        let top = (10, 20, 1);
        let landing = (10, 19, 1);
        for (up, exit) in [
            (true, RopeExit::Fence),
            (true, RopeExit::OpenWindow),
            (false, RopeExit::Fence),
            (false, RopeExit::OpenWindow),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            let start = if up { bottom } else { landing };
            p.set_resolved_position(
                start.0 as f32 + 0.5,
                start.1 as f32 + 0.5,
                start.2 as f32,
                Some(start),
            );
            p.base
                .set_forward_iso_direction(if up {
                    IsoDirections::N
                } else {
                    IsoDirections::S
                })
                .unwrap();
            p.xp.perk_list
                .retain(|(id, _)| id != "Fitness" && id != "Strength");
            p.xp.perk_list
                .extend([("Fitness".into(), 10), ("Strength".into(), 10)]);
            let mut c = PlayerController::new(p, &assets).unwrap();
            c.begin_tick(
                LocalPlayerInput::default(),
                &MovementRateInputs::default(),
                time,
            )
            .unwrap();
            c.finish_tick(time, false, &mut rand).unwrap();
            c.request_rope(bottom, top, IsoDirections::N, (top, landing), exit, up)
                .unwrap();
            let mut names = std::collections::BTreeSet::new();
            let mut states = std::collections::BTreeSet::new();
            for tick in 0..700 {
                let p = &c.player.base.moving;
                let column = p.x.floor() as i32 == top.0 && p.y.floor() as i32 == top.1;
                let rates = MovementRateInputs {
                    rope_here: column,
                    fall_floor: Some(FallFloorInputs {
                        height_above_floor: if column { p.z } else { 0.0 },
                        min_floor_z: 0,
                        natural_floor: false,
                    }),
                    ..Default::default()
                };
                let root = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput::default(),
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap_or_else(|e| panic!("rope {up} {exit:?} begin tick {tick}: {e}"));
                let p = &c.player.base.moving;
                let (x, y) = if c.rope_active() {
                    (p.x, p.y)
                } else {
                    c.climb_movement_correction()
                        .map_or((p.x + root.x, p.y + root.y), |(_, n)| (n[0], n[1]))
                };
                let z = p.z;
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("rope {up} {exit:?} tick {tick}: {e}"));
                names.extend(c.active_root_animations());
                states.insert(c.action_state().to_ascii_lowercase());
                if !c.rope_pending_or_active()
                    && !c.fence_climb_pending_or_active()
                    && !c.window_action_pending_or_active()
                {
                    break;
                }
            }
            eprintln!(
                "rope up={up} exit={exit:?}: states={states:?}, clips={names:?}, square={:?}",
                c.player.current_square
            );
            assert!(names.contains("Bob_ClimbRope"));
            assert!(states.contains(if up { "climbrope" } else { "climbdownrope" }));
            assert_eq!(
                c.player.current_square,
                Some(if up { landing } else { bottom })
            );
            assert!(!c.player.ignore_movement);
            assert!(!c.rope_pending_or_active());
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_tall_wall_and_vault() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let start = (10, 20, 0);
        let end = (10, 19, 0);
        // Use actual RNG decisions (not overwritten outcomes) for both
        // successful and failed climbs and running/sprinting vaults.
        for (wall, sprint, want_fall) in [
            (true, false, false),
            (true, false, true),
            (false, false, false),
            (false, false, true),
            (false, true, false),
            (false, true, true),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some(start));
            p.base.set_forward_iso_direction(IsoDirections::N).unwrap();
            // High fitness gives an ordinary run a nonpositive trip chance;
            // heavy load and Clumsy supply a real fall-prone input.
            if !wall {
                p.xp.perk_list.retain(|(id, _)| id != "Fitness");
                p.xp.perk_list
                    .push(("Fitness".into(), if want_fall { 0 } else { 10 }));
                if want_fall {
                    p.traits.set(
                        crate::zombie::scripting::objects::resource_location::ResourceLocation::of(
                            "Clumsy",
                        )
                        .unwrap(),
                        true,
                    );
                }
            }
            let mut c = PlayerController::new(p, &assets).unwrap();
            c.begin_tick(LocalPlayerInput::default(), &rates, time)
                .unwrap();
            c.finish_tick(time, false, &mut rand).unwrap();
            if wall {
                // Find a seed whose actual original roll has the requested
                // outcome, with a fresh state and unmodified RNG algorithm.
                let facts = WallClimbInputs {
                    easy_climbing: false,
                    nearby_zombie_penalty: 0.0,
                    gloves: WallClimbGloves::None,
                };
                let seed = (0..10000)
                    .find(|seed| {
                        WallClimb::new(
                            start,
                            end,
                            &c.player,
                            facts,
                            &mut RandAbstract::new(Random::new(*seed)),
                        )
                        .unwrap()
                        .success
                            != want_fall
                    })
                    .expect("wall seed");
                rand = RandAbstract::new(Random::new(seed));
                c.request_tall_wall_climb(start, end, 0.0, &mut rand)
                    .unwrap();
                assert_eq!(c.tall_wall_success(), Some(!want_fall));
            } else {
                let input = LocalPlayerInput {
                    move_vector: Vector2::new(0.0, -1.0),
                    run_button: true,
                    sprint_button: sprint,
                    ..Default::default()
                };
                // Hold the actor in the start square as a blocking edge
                // would, while the original movement state/gait becomes live.
                for _ in 0..12 {
                    c.begin_tick_with_rng_and_auto_drink(
                        input,
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap();
                    c.player.set_resolved_position(10.5, 20.5, 0.0, Some(start));
                    c.finish_tick(time, false, &mut rand).unwrap();
                }
                assert_eq!(c.state.ai, AiState::Movement);
                c.begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap();
                c.player.set_resolved_position(10.5, 20.5, 0.0, Some(start));
                assert!(c.request_auto_vault(start, end).unwrap());
                let f = c.state.fence.unwrap();
                assert_eq!(f.vault_sprint, sprint);
                let seed = (0..10000)
                    .find(|seed| {
                        let mut probe = f;
                        // No mutation of the real test actor during seed search.
                        let mut p = test_player(&mut RandAbstract::new(Random::new(42)));
                        p.xp = c.player.xp.clone();
                        p.traits = c.player.traits.clone();
                        probe.enter_vault(
                            &mut p,
                            c.globals.field("runningEnduranceReduce"),
                            &mut RandAbstract::new(Random::new(*seed)),
                        );
                        probe.vault_fall == want_fall
                    })
                    .expect("vault seed");
                rand = RandAbstract::new(Random::new(seed));
                c.finish_tick(time, false, &mut rand).unwrap();
                assert!(c.state.fence.is_some());
            }
            let mut clips = std::collections::BTreeSet::new();
            let mut reached = false;
            let mut getup = false;
            for tick in 0..400 {
                let root = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput::default(),
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap_or_else(|e| {
                        panic!("wall={wall} sprint={sprint} fall={want_fall} tick {tick}: {e}")
                    });
                if wall && c.state.ai == AiState::ClimbWall {
                    let started = c
                        .state
                        .wall_climb
                        .as_ref()
                        .expect("active wall climb")
                        .started;
                    assert_eq!(
                        c.climb_movement_correction().is_some(),
                        !started,
                        "only the pre-ClimbFenceStarted alignment may override root motion"
                    );
                }
                let p = &c.player.base.moving;
                let (mut x, mut y) = c
                    .climb_movement_correction()
                    .map_or((p.x + root.x, p.y + root.y), |(_, n)| (n[0], n[1]));
                // Failed wall attempts have no collision exception.
                if wall && want_fall {
                    x = x.clamp(10.01, 10.99);
                    y = y.clamp(20.01, 20.99);
                }
                let sq = (x.floor() as i32, y.floor() as i32, 0);
                c.player.set_resolved_position(x, y, 0.0, Some(sq));
                reached |= sq == end;
                c.finish_tick(time, false, &mut rand).unwrap_or_else(|e| {
                    panic!("wall={wall} sprint={sprint} fall={want_fall} tick {tick}: {e}")
                });
                clips.extend(c.active_root_animations());
                getup |= c.action_state() == "getup";
                if !c.fence_climb_pending_or_active() && c.action_state() == "idle" {
                    break;
                }
            }
            eprintln!("wall={wall} sprint={sprint} fall={want_fall}: {} reached {reached} getup {getup} clips {clips:?}",c.action_state());
            assert!(!c.fence_climb_pending_or_active());
            assert!(!c.player.ignore_movement);
            if wall {
                assert_eq!(reached, !want_fall);
            } else {
                let expected = match (sprint, want_fall) {
                    (false, false) => "Bob_ValultOver_Run",
                    (false, true) => "Bob_ValultOver_RunFail",
                    (true, false) => "Bob_ValultOver_Sprint",
                    (true, true) => "Bob_ValultOver_SprintFail",
                };
                assert!(clips.contains(expected), "missing {expected}");
                assert_eq!(getup, want_fall);
            }
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_height_falling() {
        use super::super::player_gravity::FallFloorInputs;
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        for height in [0.2f32, 0.4, 1.0, 2.0, 3.0, 4.0] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, height, Some((10, 20, height.floor() as i32)));
            let mut c = PlayerController::new(p, &assets).unwrap();
            let mut saw_fall = false;
            let mut saw_knocked = false;
            let mut saw_getup = false;
            let mut impact = None;
            let mut clips = std::collections::BTreeSet::new();
            for tick in 0..600 {
                let z = c.player.base.moving.z;
                let rates = MovementRateInputs {
                    fall_floor: Some(FallFloorInputs {
                        height_above_floor: z,
                        min_floor_z: 0,
                        natural_floor: false,
                    }),
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput::default(),
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap_or_else(|e| panic!("height {height} tick {tick} begin: {e}"));
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + d.x, p.y + d.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("height {height} tick {tick}: {e}"));
                if let Some(land) = c.take_landing_impact() {
                    impact = Some(land);
                }
                let state = c.action_state();
                saw_fall |= state == "falling";
                saw_knocked |= state == "knockeddown";
                saw_getup |= state == "getup";
                clips.extend(c.active_root_animations());
                if z == 0.0
                    && (state == "idle" && !c.height_fall_active() && !c.player.is_dead()
                        || state == "onground" && c.player.is_dead())
                {
                    break;
                }
            }
            eprintln!(
                "height {height}: state {}, clips {clips:?}, impact {impact:?}, health {}",
                c.action_state(),
                c.player.body_damage.overall_body_health
            );
            assert_eq!(c.player.base.moving.z, 0.0);
            assert_eq!(saw_fall, height >= 1.0);
            assert_eq!(impact.is_some(), height >= 0.4);
            if (0.5..1.5).contains(&height) {
                assert!(clips.contains("Bob_FallLanding_Heavy"));
            }
            if (1.5..3.5).contains(&height) {
                assert!(saw_knocked && saw_getup, "height {height} recovery");
                assert!(!c.player.block_movement && !c.player.ignore_movement);
            }
            if height < 3.5 {
                assert_eq!(c.action_state(), "idle");
            } else {
                assert!(c.player.is_dead());
                assert_eq!(c.action_state(), "onground");
            }
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_collision_reactions() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let sprint = LocalPlayerInput {
            move_vector: LocalPlayerInput::keyboard_move_vector(
                true, false, true, false, true, true,
            ),
            run_button: true,
            sprint_button: true,
            ..Default::default()
        };
        let run = LocalPlayerInput {
            sprint_button: false,
            ..sprint
        };
        // Modes: wall, ordinary running bump, tree trip, sprint character
        // fall, and sprint character fall on a bush square (ordering).
        for mode in 0..5 {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            p.base.set_forward_iso_direction(IsoDirections::W).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            let gait = if mode == 1 { run } else { sprint };
            let advance =
                |c: &mut PlayerController, delta: Vector2, rand: &mut RandAbstract<Random>| {
                    let p = &c.player.base.moving;
                    let (x, y) = (p.x + delta.x, p.y + delta.y);
                    c.player.set_resolved_position(
                        x,
                        y,
                        p.z,
                        Some((x.floor() as i32, y.floor() as i32, 0)),
                    );
                    c.finish_tick(time, false, rand).unwrap();
                };
            for _ in 0..30 {
                let d = c.begin_tick(gait, &rates, time).unwrap();
                advance(&mut c, d, &mut rand);
            }
            assert_eq!(
                c.action_state().to_ascii_lowercase(),
                if mode == 1 { "run" } else { "sprint" }
            );
            let terrain = if mode == 2 {
                MovementRateInputs {
                    in_trees: true,
                    in_trees_no_bush: true,
                    tree_slow_factor: Some(0.5),
                    ..rates.clone()
                }
            } else if mode == 4 {
                // A bush downgrades sprint without itself causing a trip.
                MovementRateInputs {
                    in_trees: true,
                    ..rates.clone()
                }
            } else {
                rates.clone()
            };
            let d = if mode >= 3 {
                let before = rand.id();
                let mut corrected = Vector2::default();
                let (root, bumps) = c
                    .begin_tick_with_contacts(
                        gait,
                        &terrain,
                        time,
                        &mut rand,
                        |_| Ok(()),
                        |player, root| {
                            assert!(
                                player.is_sprinting(),
                                "separate must precede the bush sprint downgrade"
                            );
                            assert_eq!(player.base.moving.weight, 0.3);
                            let p = &player.base.moving;
                            let facts = CharacterContact {
                                id: 7,
                                x: p.x - 0.2,
                                y: p.y + 0.1,
                                from_behind: true,
                                npc_player: false,
                                reanimated_grapple_only: false,
                                recent_bump: false,
                            };
                            corrected = Vector2::new(root.x + 0.01, root.y);
                            Ok((corrected, vec![facts, facts]))
                        },
                    )
                    .unwrap();
                assert_eq!(root, corrected);
                assert_eq!(bumps.len(), 1, "same actor must not bump twice");
                let bump = bumps[0];
                assert_eq!(bump.player_side, BumpSide::Left);
                assert_eq!(bump.target_side, BumpSide::Right);
                assert!(bump.fall && bump.report_was_bumped && bump.target_hit_from_behind);
                // Even the unconditional sprint fall evaluates Rand.Next
                // once before the sprint condition. No draw for duplicate.
                // IsoGameCharacter.updateDirt rolls once for one who runs or sprints.
                assert_eq!(rand.id(), (before + 2) % 10000);
                if mode == 4 {
                    assert!(!c.player.is_sprinting());
                }
                root
            } else {
                c.begin_tick(gait, &terrain, time).unwrap()
            };
            let before = rand.id();
            let p = &c.player.base.moving;
            match mode {
                0 => {
                    assert_eq!(c.player.base.forward_iso_direction(), IsoDirections::W);
                    assert!(c
                        .apply_wall_contact(WallContact {
                            west: true,
                            wall_type: 4,
                            ..Default::default()
                        })
                        .unwrap());
                    assert_eq!(rand.id(), before);
                }
                1 => {
                    let facts = CharacterContact {
                        id: 7,
                        x: p.x - 0.2,
                        y: p.y + 0.1,
                        from_behind: false,
                        npc_player: false,
                        reanimated_grapple_only: false,
                        recent_bump: false,
                    };
                    let result = c
                        .apply_character_contact(facts, &mut rand)
                        .unwrap()
                        .unwrap();
                    assert_eq!(result.player_side, BumpSide::Left);
                    assert!(!result.fall && !result.report_was_bumped);
                    assert_eq!(rand.id(), before);
                    assert_eq!(c.apply_character_contact(facts, &mut rand).unwrap(), None);
                }
                _ => assert!(c.state.bump_fall),
            }
            advance(
                &mut c,
                if mode == 0 { Vector2::default() } else { d },
                &mut rand,
            );
            let mut saw_reaction = false;
            let mut saw_getup = false;
            let mut saw_fall = false;
            let mut saw_stagger_clear = false;
            for _ in 0..600 {
                let clips = c.active_root_animations();
                saw_reaction |= clips.iter().any(|n| {
                    n == if mode == 0 {
                        "Bob_SprintIntoWall"
                    } else {
                        "Bob_Run_BumpL"
                    }
                });
                saw_fall |= clips.iter().any(|n| n == "Bob_RunStumble");
                saw_getup |= c.action_state().eq_ignore_ascii_case("getup");
                if c.state.ai == AiState::Bumped && c.state.bump_done && !c.state.bump_staggered {
                    saw_stagger_clear = true;
                }
                if c.action_state().eq_ignore_ascii_case("idle") {
                    break;
                }
                let d = c
                    .begin_tick(LocalPlayerInput::default(), &rates, time)
                    .unwrap();
                advance(&mut c, d, &mut rand);
            }
            assert!(saw_reaction);
            assert_eq!(saw_fall, mode >= 2);
            assert_eq!(saw_getup, mode != 1);
            if mode != 0 {
                assert!(
                    saw_stagger_clear,
                    "BumpStaggered=false must come from the actual bump clip"
                );
            }
            assert_eq!(c.action_state().to_ascii_lowercase(), "idle");
            assert!(!c.player.block_movement && !c.player.ignore_movement && !c.player.on_floor);
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_tree_damage_event_tracks() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs {
            in_trees: true,
            in_trees_no_bush: true,
            tree_slow_factor: Some(0.5),
            ..Default::default()
        };
        for (run, clip) in [(false, "Bob_WalkTrees"), (true, "Bob_RunTrees")] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut p = test_player(&mut rand);
            p.set_resolved_position(10.5, 20.5, 0.0, Some((10, 20, 0)));
            p.base.set_forward_iso_direction(IsoDirections::W).unwrap();
            let mut c = PlayerController::new(p, &assets).unwrap();
            let input = LocalPlayerInput {
                move_vector: LocalPlayerInput::keyboard_move_vector(
                    true, false, true, false, run, true,
                ),
                run_button: run,
                ..Default::default()
            };
            let mut saw_clip = false;
            let mut saw_damage_event = false;
            for _ in 0..120 {
                let d = c.begin_tick(input, &rates, time).unwrap();
                let p = &c.player.base.moving;
                let (x, y) = (p.x + d.x, p.y + d.y);
                c.player.set_resolved_position(
                    x,
                    y,
                    p.z,
                    Some((x.floor() as i32, y.floor() as i32, 0)),
                );
                let before = rand.id();
                c.finish_tick(time, false, &mut rand).unwrap();
                let steps = c.take_footsteps().len() as i32;
                let draws = (rand.id() - before + 10000) % 10000;
                let active = c.active_root_animations().iter().any(|n| n == clip);
                saw_clip |= active;
                // Original tree nodes emit one RNG-bearing Footstep at
                // 20/65% and DamageWhileInTrees at 50%. The latter draws at
                // least twice (part + chance), even when no injury occurs.
                if active && draws >= steps + 2 {
                    saw_damage_event = true;
                }
            }
            assert!(
                saw_clip && saw_damage_event,
                "missing real tree event track {clip}"
            );
        }
    }

    /// Run explicitly with the pinned game's install directory; nothing from the game is committed.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_aim_and_strafe() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let mut rand = RandAbstract::new(Random::new(42));
        let mut p = test_player(&mut rand);
        let aim = Vector2::new(0.0, -1.0);
        p.base.set_forward_direction(aim.x, aim.y).unwrap();
        let mut c = PlayerController::new(p, &assets).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        // Mouse faces north throughout while keyboard moves west: the
        // original two-dimensional strafe field, not a forward walk.
        for (moving, aiming, crouch_down, sneaking, root) in [
            (false, true, false, false, "aim"),
            (true, true, false, false, "strafe"),
            (false, true, false, false, "aim"),
            (false, true, true, true, "aim"),
            (true, true, false, true, "strafe"),
            (true, false, false, true, "movement"),
            (false, false, false, true, "idle"),
        ] {
            let mut displacement = Vector2::default();
            let mut strafe_steps = 0;
            for tick in 0..90 {
                let input = LocalPlayerInput {
                    move_vector: LocalPlayerInput::keyboard_move_vector(
                        moving, false, moving, false, false, true,
                    ),
                    aim_button: aiming,
                    aim_vector: if aiming { aim } else { Vector2::default() },
                    crouch_button: crouch_down,
                    ..Default::default()
                };
                let delta = c.begin_tick(input, &rates, time).unwrap();
                // Exclude outgoing transition displacement from the steady-state direction test.
                if tick >= 60 {
                    displacement.x += delta.x;
                    displacement.y += delta.y;
                }
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + delta.x, p.y + delta.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{root} sneak={sneaking} tick={tick}: {e}"));
                strafe_steps += c
                    .take_footsteps()
                    .iter()
                    .filter(|step| step.kind == "strafe")
                    .count();
                assert_eq!(c.player.sneaking, sneaking);
                if aiming && tick >= 60 {
                    assert!(c.player.aiming);
                    assert_eq!(c.player.base.forward_direction, aim);
                    assert!(!c.player.is_running() && !c.player.is_sprinting());
                    assert!(c.animation_player.character_allows_twist);
                    assert_eq!(c.animation_player.shoulder_twist_weight, 1.0);
                }
            }
            assert_eq!(c.action_state().to_ascii_lowercase(), root);
            let active = c.active_root_animations();
            if aiming {
                // The original actiongroup has no transition into aim-sneak.
                // Sneaking while aiming keeps that flag but uses the normal
                // aim and strafe AnimSets, not an invented crouched aim clip.
                assert!(
                    active.iter().any(|name| name == "Bob_IdleAim1Hand"),
                    "{active:?}"
                );
            }
            if root == "strafe" {
                assert_eq!(c.state.ai, AiState::Strafe);
                assert!(c.state.state_strafe_aim && c.state.state_strafe_speed > 0.0);
                assert!(c
                    .player
                    .action_context
                    .get_child_state_names()
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case("aim-strafe")));
                assert!(
                    c.animator
                        .tracks()
                        .iter()
                        .any(|track| track.layer_depth == 0
                            && track.get_blend_weight() > 0.01
                            && track.name.to_ascii_lowercase().starts_with("bob_strafe_")),
                    "no weighted lateral strafe track: {:?}",
                    c.animator
                        .tracks()
                        .iter()
                        .map(|t| (&t.name, t.get_blend_weight()))
                        .collect::<Vec<_>>()
                );
                assert!(
                    displacement.x < 0.0,
                    "strafe root did not move west: {displacement:?}"
                );
                assert!(strafe_steps > 0);
            } else if root == "aim" {
                assert_eq!(c.state.ai, AiState::Aim);
                assert!(c.state.state_aim && !c.state.state_aim_floor);
                assert_eq!(c.state.state_aim_floor_distance, 0.0);
            }
            if !aiming {
                assert!(!c.player.aiming);
                let expected = if moving {
                    "Bob_WalkSneak"
                } else {
                    "Bob_IdleSneak"
                };
                assert!(active.iter().any(|name| name == expected), "{active:?}");
            }
            assert_eq!(
                c.skin_palette(assets.skinning()).unwrap().len(),
                assets.skinning().num_bones()
            );
        }
    }

    /// Run explicitly with the pinned game's install directory; nothing from the game is committed.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_sneak_locomotion() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let mut rand = RandAbstract::new(Random::new(42));
        let p = test_player(&mut rand);
        let mut c = PlayerController::new(p, &assets).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        // Hold the first press across a whole idle phase, release for walking,
        // run while crouched, repeat with wall geometry, then toggle off.
        let mut sneak_steps = Vec::new();
        for (moving, run, down, wall, sneaking, state, clip) in [
            (false, false, true, false, true, "idle", "Bob_IdleSneak"),
            (true, false, false, false, true, "movement", "Bob_WalkSneak"),
            (true, true, false, false, true, "run", "Bob_RunSneak"),
            (false, false, false, true, true, "idle", "Bob_IdleLowSneak"),
            (
                true,
                false,
                false,
                true,
                true,
                "movement",
                "Bob_WalkLowSneak",
            ),
            (true, true, false, true, true, "run", "Bob_RunLowSneak"),
            (false, false, true, true, false, "idle", ""),
        ] {
            let rates = MovementRateInputs {
                near_wall_crouching: wall,
                ..Default::default()
            };
            let mut distance = 0.0;
            for tick in 0..90 {
                let input = LocalPlayerInput {
                    move_vector: LocalPlayerInput::keyboard_move_vector(
                        moving, false, moving, false, run, true,
                    ),
                    run_button: run,
                    crouch_button: down,
                    ..Default::default()
                };
                let delta = c.begin_tick(input, &rates, time).unwrap();
                distance += delta.get_length();
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + delta.x, p.y + delta.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{clip} tick={tick}: {e}"));
                assert_eq!(c.player.sneaking, sneaking);
                assert_eq!(c.player.near_wall_crouching, wall && sneaking);
                sneak_steps.extend(c.take_footsteps().into_iter().map(|step| step.kind));
            }
            assert_eq!(c.action_state().to_ascii_lowercase(), state);
            let active = c.active_root_animations();
            if sneaking {
                assert!(
                    active.iter().any(|name| name == clip),
                    "expected {clip}, actual {active:?}"
                );
            } else {
                assert!(
                    !active.is_empty()
                        && active
                            .iter()
                            .all(|name| !name.to_ascii_lowercase().contains("sneak")),
                    "standing idle still selects sneak animations: {active:?}"
                );
            }
            if moving {
                assert!(distance > 0.0, "{clip} has no animation root motion");
            }
            assert_eq!(
                c.skin_palette(assets.skinning()).unwrap().len(),
                assets.skinning().num_bones()
            );
        }
        assert!(sneak_steps.iter().any(|kind| kind == "sneak_walk"));
        assert!(sneak_steps.iter().any(|kind| kind == "sneak_run"));
    }

    /// Run explicitly with the pinned game's install directory; nothing from the game is committed.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_blunt_melee() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        for (weapon, critical_chance, run, sprint, floor_clip) in [
            ("1handed", Some(0.0), false, false, None),
            ("2handed", Some(100.0), false, false, None),
            ("1handed", None, false, false, None),
            ("1handed", Some(0.0), true, false, None),
            ("1handed", Some(0.0), false, true, None),
            ("1handed", None, false, false, Some("Bob_AttackFloor1Hand")),
            ("2handed", None, false, false, Some("Bob_AttackFloorBat")),
            ("knife", None, false, false, Some("Bob_AttackFloorStab")),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            let time = PlayerFrameTime {
                multiplier: 1.6,
                thirty_fps_multiplier: 1.0,
                real_seconds: 1.0 / 30.0,
                animation_delta: 1.0 / 30.0,
                delta_minutes_per_day: 1.0,
                world_seconds: 0.0,
            };
            let rates = MovementRateInputs::default();
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            for tick in 0..180 {
                if tick == 20 {
                    c.set_melee_request(Some(MeleeRequest {
                        floor_target: floor_clip.map(|_| 7),
                        item: 7,
                        native_id: 123,
                        base_speed: 1.0,
                        skill: 0,
                        speed_multiplier: 1.0,
                        critical_chance,
                        overhead: false,
                    }));
                }
                let input = LocalPlayerInput {
                    aim_button: true,
                    aim_vector: Vector2::new(1.0, 0.0),
                    run_button: run,
                    sprint_button: sprint,
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("begin {weapon} tick {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("finish {weapon} tick {tick}: {e}"));
                clips.extend(c.active_melee_animations());
                contacts.extend(c.take_melee_contacts());
            }
            eprintln!("melee weapon={weapon} run={run} sprint={sprint} clips={clips:?} contacts={contacts:?}");
            assert!(!clips.is_empty());
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].native_id, 123);
            if let Some(clip) = floor_clip {
                assert!(clips.contains(clip), "expected {clip}, found {clips:?}");
                assert_eq!(contacts[0].floor_target, Some(7));
                assert_eq!(contacts[0].reaction, "Floor");
            }
            assert!(!c.melee_active(), "attack child did not exit");
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_handgun_fire_and_reload() {
        real_detachable_firearm_graph(
            "handgun",
            "",
            "handgun",
            "Bob_AttackHandgun",
            "Bob_IdleAimHandgun",
            "Bob_Reload_Handgun_Load",
            "Bob_Reload_Handgun_Rack",
        );
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_single_rifle_fire_and_reload() {
        real_detachable_firearm_graph(
            "firearm",
            "Single",
            "boltaction",
            "Bob_AttackRifle",
            "Bob_IdleAimRifle",
            "Bob_Reload_Rifle_Load",
            "Bob_Reload_Bolt_Rack",
        );
    }

    fn real_detachable_firearm_graph(
        weapon: &'static str,
        mode: &'static str,
        reload_type: &'static str,
        shot_clip: &str,
        empty_clip: &str,
        load_clip: &str,
        rack_clip: &str,
    ) {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for empty in [false, true] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            c.set_firearm_mode(mode);
            c.state.ranged_weapon = true;
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            for tick in 0..240 {
                if tick == 20 {
                    c.set_firearm_request(Some(FirearmRequest {
                        item: 7,
                        native_id: 123,
                        empty,
                        by_script: false,
                        single_shoot_speed: 1.0,
                        auto_shoot_speed: 1.0,
                        vertical_aim_angle: 0.0,
                        recoil_var_y: 0.0,
                    }));
                }
                let input = LocalPlayerInput {
                    aim_button: true,
                    aim_vector: Vector2::new(1.0, 0.0),
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("handgun begin {empty} tick {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("handgun finish {empty} tick {tick}: {e}"));
                clips.extend(c.active_firearm_animations());
                contacts.extend(c.take_firearm_contacts());
            }
            assert!(
                clips.contains(if empty { empty_clip } else { shot_clip }),
                "{clips:?}"
            );
            assert_eq!(
                contacts,
                vec![FirearmContact {
                    item: 7,
                    native_id: 123,
                    kind: if empty {
                        FirearmContactKind::DryFire
                    } else {
                        FirearmContactKind::Shot
                    }
                }]
            );
            assert!(!c.firearm_active());
        }
        for (kind, clip, contact) in [
            (
                FirearmActionKind::InsertMagazine,
                load_clip,
                FirearmActionContactKind::InsertMagazine,
            ),
            (
                FirearmActionKind::EjectMagazine,
                load_clip,
                FirearmActionContactKind::EjectMagazine,
            ),
            (
                FirearmActionKind::Rack,
                rack_clip,
                FirearmActionContactKind::Rack,
            ),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            c.set_firearm_mode(mode);
            c.state.ranged_weapon = true;
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            for tick in 0..300 {
                if tick == 20 {
                    c.request_firearm_action(FirearmActionRequest {
                        item: 7,
                        native_id: 123,
                        kind,
                        reload_type,
                        reload_speed: 1.0,
                    })
                    .unwrap();
                }
                let d = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput::default(),
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap_or_else(|e| panic!("reload begin {kind:?} tick {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("reload finish {kind:?} tick {tick}: {e}"));
                clips.extend(c.active_window_aux_animations());
                contacts.extend(c.take_firearm_action_contacts());
            }
            assert!(clips.contains(clip), "{kind:?}: {clips:?}");
            assert_eq!(
                contacts,
                vec![
                    FirearmActionContact {
                        item: 7,
                        native_id: 123,
                        kind: contact
                    },
                    FirearmActionContact {
                        item: 7,
                        native_id: 123,
                        kind: FirearmActionContactKind::Finished
                    }
                ]
            );
            assert!(!c.firearm_action_active());
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_magazine_rounds() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for (kind, contact) in [
            (
                MagazineActionKind::Load,
                FirearmActionContactKind::InsertBullet,
            ),
            (
                MagazineActionKind::Unload,
                FirearmActionContactKind::RemoveBullet,
            ),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            let mut contact_ticks = Vec::new();
            for tick in 0..240 {
                if tick == 20 {
                    c.request_magazine_action(MagazineActionRequest {
                        item: 7,
                        native_id: 123,
                        kind,
                        reload_speed: 0.8,
                        remaining: 3,
                    })
                    .unwrap();
                }
                let d = c
                    .begin_tick_with_rng_and_auto_drink(
                        LocalPlayerInput::default(),
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap_or_else(|e| panic!("magazine begin {kind:?} tick {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("magazine finish {kind:?} tick {tick}: {e}"));
                clips.extend(c.active_window_aux_animations());
                for event in c.take_firearm_action_contacts() {
                    if event.kind == contact {
                        contact_ticks.push(tick);
                    }
                    contacts.push(event);
                }
            }
            eprintln!("magazine {kind:?}: clips={clips:?}, contacts={contacts:?}, contact_ticks={contact_ticks:?}");
            assert!(
                clips.contains("Bob_IdleLoadMagazine"),
                "{kind:?}: {clips:?}"
            );
            let mut expected = vec![
                FirearmActionContact {
                    item: 7,
                    native_id: 123,
                    kind: contact
                };
                3
            ];
            expected.push(FirearmActionContact {
                item: 7,
                native_id: 123,
                kind: FirearmActionContactKind::Finished,
            });
            assert_eq!(contacts, expected);
            assert!(
                contact_ticks
                    .windows(2)
                    .all(|w| (37..=38).contains(&(w[1] - w[0]))),
                "{contact_ticks:?}"
            );
            assert!(!c.firearm_action_active());
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_moving_melee_and_stomp() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for (weapon, starts_moving, stops_moving) in [
            ("1handed", true, false),
            ("1handed", false, false),
            ("1handed", true, true),
            ("knife", true, false),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            let mut travel = 0.0;
            for tick in 0..180 {
                if tick == 20 {
                    c.set_melee_request(Some(MeleeRequest {
                        floor_target: None,
                        item: 7,
                        native_id: 123,
                        base_speed: 1.0,
                        skill: 0,
                        speed_multiplier: 1.0,
                        critical_chance: Some(100.0),
                        overhead: false,
                    }));
                }
                let moving = if starts_moving {
                    !stops_moving || tick < 30
                } else {
                    tick >= 30
                };
                let input = LocalPlayerInput {
                    aim_button: true,
                    aim_vector: Vector2::new(1.0, 0.0),
                    move_vector: if moving {
                        Vector2::new(0.0, 1.0)
                    } else {
                        Vector2::default()
                    },
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("begin {weapon} tick {tick}: {e}"));
                if c.melee_active() {
                    travel += d.get_length();
                }
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("finish {weapon} tick {tick}: {e}"));
                clips.extend(c.active_melee_animations());
                contacts.extend(c.take_melee_contacts());
            }
            eprintln!("moving weapon={weapon} starts={starts_moving} stops={stops_moving} clips={clips:?} travel={travel} contacts={contacts:?}");
            assert_eq!(contacts.len(), 1);
            assert!(travel > 0.0);
            assert!(!c.melee_active());
            if weapon == "knife" {
                assert!(clips.contains("Bob_AttackKnife01_Hit"));
                assert!(!contacts[0].critical);
            }
        }
        for (weapon, aiming, moving, run, sneak) in [
            ("", false, false, false, false),
            ("2handed", false, false, false, false),
            ("knife", false, false, false, false),
            ("1handed", true, false, false, false),
            ("", false, true, false, false),
            ("", false, true, true, false),
            ("1handed", true, true, false, false),
            ("", false, false, false, true),
            ("", false, true, false, true),
            ("1handed", true, false, false, true),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            let mut contacts = Vec::new();
            let mut clips = std::collections::BTreeSet::new();
            let mut cooldown = false;
            for tick in 0..120 {
                if tick == 10 {
                    c.set_stomp_request(Some(7));
                }
                let input = LocalPlayerInput {
                    melee_pressed: tick == 10,
                    aim_button: aiming,
                    aim_vector: Vector2::new(1.0, 0.0),
                    move_vector: Vector2::new(0.0, f32::from(u8::from(moving))),
                    run_button: run,
                    crouch_button: sneak && tick == 2,
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("stomp begin {weapon} {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("stomp finish {weapon} {tick}: {e}"));
                if c.stomp_active() {
                    clips.extend(c.active_root_animations());
                    clips.extend(c.active_child_animations("stomp"));
                }
                cooldown |= c.melee_delay() > 0.0;
                contacts.extend(c.take_stomp_contacts());
                assert!(c.take_shove_contacts().is_empty());
            }
            eprintln!(
                "stomp weapon={weapon} aim={aiming} moving={moving} run={run} sneak={sneak} clips={clips:?} contacts={contacts:?} cooldown={cooldown}"
            );
            assert_eq!(contacts, [7]);
            assert!(!c.stomp_active());
            assert!(cooldown);
            assert!(clips.iter().any(|s| s.starts_with("Bob_AttackFloorStamp")));
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_unarmed_shove() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let mut rand = RandAbstract::new(Random::new(42));
        let p = test_player(&mut rand);
        let mut c = PlayerController::new(p, &assets).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        let mut contacts = 0;
        let mut saw_shove = false;
        let mut max_delay = 0.0f32;
        for tick in 0..180 {
            let input = LocalPlayerInput {
                melee_pressed: tick == 5,
                // walking when the key goes down
                move_vector: Vector2::new(0.0, f32::from(u8::from(tick < 8))),
                ..Default::default()
            };
            let d = c
                .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                .unwrap();
            let m = &c.player.base.moving;
            let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
            c.player.set_resolved_position(
                x,
                y,
                z,
                Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
            );
            c.finish_tick(time, false, &mut rand)
                .unwrap_or_else(|e| panic!("shove tick {tick}: {e}"));
            saw_shove |= (c.active_root_animations().iter())
                .chain(&c.active_child_animations("shove"))
                .any(|a| a == "Bob_Shove");
            contacts += c.take_shove_contacts().len();
            max_delay = max_delay.max(c.melee_delay());
        }
        assert!(saw_shove, "original Bob_Shove did not play");
        assert_eq!(contacts, 1);
        assert_eq!(c.action_state(), "idle");
        assert_eq!(max_delay, 8.0, "original SetMeleeDelay End event");
        assert_eq!(c.melee_delay(), 0.0);
    }

    /// One blast, and a second one while the player still reacts to the first: the game's own clips play and end.
    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_blast_reaction() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for blasts in [&[10][..], &[10, 16]] {
            for moving in [false, true] {
                let mut rand = RandAbstract::new(Random::new(42));
                let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
                let mut reacted = 0;
                for tick in 0..150 {
                    if blasts.contains(&tick) {
                        c.request_blast_reaction(false);
                    }
                    let input = LocalPlayerInput {
                        move_vector: Vector2::new(0.0, f32::from(u8::from(moving))),
                        ..Default::default()
                    };
                    c.begin_tick_with_rng_and_auto_drink(
                        input,
                        &rates,
                        time,
                        &mut rand,
                        |_| Ok(()),
                    )
                    .unwrap();
                    c.finish_tick(time, false, &mut rand)
                        .unwrap_or_else(|e| panic!("blast tick {tick} {blasts:?}: {e}"));
                    let playing = c.active_child_animations("hitreactionpvp");
                    reacted += i32::from(playing.iter().any(|a| a == "Bob_HitReact_01"));
                }
                assert!(reacted > 5, "no reaction {blasts:?} {moving}");
                assert!(!c.state.blast_reaction && !c.state.blast_active);
                let end = if moving { "movement" } else { "idle" };
                assert_eq!(c.action_state(), end);
            }
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_aimed_shove() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        for (weapon, moving, run, sprint) in [
            ("", false, false, false),
            ("1handed", false, false, false),
            ("1handed", true, false, false),
            ("", false, true, false),
            ("1handed", true, true, false),
            ("", false, false, true),
        ] {
            let mut rand = RandAbstract::new(Random::new(42));
            let mut c = PlayerController::new(test_player(&mut rand), &assets).unwrap();
            c.state.equipment_weapon = weapon;
            let mut contacts = 0;
            let mut seen = false;
            for tick in 0..150 {
                let input = LocalPlayerInput {
                    aim_button: true,
                    aim_vector: Vector2::new(1.0, 0.0),
                    move_vector: if moving {
                        Vector2::new(0.0, 1.0)
                    } else {
                        Vector2::default()
                    },
                    melee_pressed: tick == 20 || tick == 85,
                    run_button: run,
                    sprint_button: sprint,
                    ..Default::default()
                };
                let d = c
                    .begin_tick_with_rng_and_auto_drink(input, &rates, time, &mut rand, |_| Ok(()))
                    .unwrap_or_else(|e| panic!("aimed shove begin {weapon} {moving} {tick}: {e}"));
                let m = &c.player.base.moving;
                let (x, y, z) = (m.x + d.x, m.y + d.y, m.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("aimed shove finish {weapon} {moving} {tick}: {e}"));
                seen |= c
                    .player
                    .action_context
                    .get_child_state_names()
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case("shoveAim"));
                contacts += c.take_shove_contacts().len();
            }
            assert!(
                seen,
                "aimed shove substate absent {weapon} {moving} run={run} sprint={sprint}"
            );
            assert_eq!(
                contacts, 2,
                "wrong contact count {weapon} {moving} run={run} sprint={sprint}"
            );
            assert!(!c.shove_active(), "shove stuck {weapon} {moving}");
        }
    }

    #[test]
    #[ignore = "requires original game assets (PZ_ROOT)"]
    fn real_player_asset_locomotion() {
        let root = std::env::var_os("PZ_ROOT").expect("PZ_ROOT");
        let fs = ZomboidFileSystem::init(std::path::Path::new(&root)).unwrap();
        let assets = PlayerLocomotionAssets::load(&fs).unwrap();
        let mut rand = RandAbstract::new(Random::new(42));
        let p = test_player(&mut rand);
        let mut c = PlayerController::new(p, &assets).unwrap();
        let time = PlayerFrameTime {
            multiplier: 1.6,
            thirty_fps_multiplier: 1.0,
            real_seconds: 1.0 / 30.0,
            animation_delta: 1.0 / 30.0,
            delta_minutes_per_day: 1.0,
            world_seconds: 0.0,
        };
        let rates = MovementRateInputs::default();
        // First run the four root gait states; then exercise a right-angle and
        // an about-face with real turning child states/clip masks.
        let mut footstep_count = 0;
        let mut turning_child_seen = false;
        for (keys, run, sprint, expected) in [
            ([false, false, false, false], false, false, "idle"),
            ([true, false, true, false], false, false, "movement"),
            ([true, false, true, false], true, false, "run"),
            ([true, false, true, false], true, true, "sprint"),
            ([true, false, false, true], false, false, "movement"),
            ([false, true, true, false], false, false, "movement"),
            ([false, false, false, false], false, false, "idle"),
        ] {
            let mut root = 0.0f32;
            let mut actual_displacement = Vector2::default();
            let moving = keys.iter().any(|v| *v);
            for tick in 0..90 {
                let input = LocalPlayerInput {
                    move_vector: LocalPlayerInput::keyboard_move_vector(
                        keys[0], keys[1], keys[2], keys[3], run, true,
                    ),
                    run_button: run,
                    sprint_button: sprint,
                    ..Default::default()
                };
                let delta = c.begin_tick(input, &rates, time).unwrap();
                root += delta.get_length();
                actual_displacement.x += delta.x;
                actual_displacement.y += delta.y;
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + delta.x, p.y + delta.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, &mut rand)
                    .unwrap_or_else(|e| panic!("{expected} keys={keys:?} tick={tick}: {e}"));
                if tick >= 15 {
                    assert_eq!(
                        c.action_state().to_ascii_lowercase(),
                        expected,
                        "unstable gait at tick {tick} keys={keys:?}"
                    );
                }
                turning_child_seen |= c
                    .player
                    .action_context
                    .get_child_state_names()
                    .iter()
                    .any(|s| s.to_ascii_lowercase().starts_with("turning"));
                footstep_count += c.take_footsteps().len();
                assert!(c.pose().is_some());
            }
            assert_eq!(c.action_state().to_ascii_lowercase(), expected);
            if moving {
                assert!(root > 0.0, "moving state {expected} has no animation root");
                let dir = c.player.base.forward_direction;
                assert!(actual_displacement.x * dir.x + actual_displacement.y * dir.y > 0.0,
                    "root displacement {actual_displacement:?} opposes target {dir:?} in {expected}");
            }
            assert_eq!(
                c.skin_palette(assets.skinning()).unwrap().len(),
                assets.skinning().num_bones()
            );
        }
        assert!(
            turning_child_seen,
            "direction changes did not select the real turning graph"
        );
        assert!(footstep_count > 0, "locomotion graph emitted no footsteps");

        // Force a near-threshold initial condition, then let the real endurance
        // calculation and animation graph select the less strenuous gait.
        use crate::zombie::scripting::objects::moodle_type::MoodleType;
        c.player.stats.set(CharacterStat::Endurance, 0.5001);
        let step =
            |c: &mut PlayerController, rand: &mut RandAbstract<Random>, input: LocalPlayerInput| {
                let delta = c.begin_tick(input, &rates, time).unwrap();
                let p = &c.player.base.moving;
                let (x, y, z) = (p.x + delta.x, p.y + delta.y, p.z);
                c.player.set_resolved_position(
                    x,
                    y,
                    z,
                    Some((x.floor() as i32, y.floor() as i32, z.floor() as i32)),
                );
                c.finish_tick(time, false, rand).unwrap();
            };
        let sprint = LocalPlayerInput {
            move_vector: LocalPlayerInput::keyboard_move_vector(
                true, false, true, false, true, true,
            ),
            run_button: true,
            sprint_button: true,
            ..Default::default()
        };
        for _ in 0..30 {
            step(&mut c, &mut rand, sprint);
        }
        assert_eq!(c.player.moodles.get_moodle_level(MoodleType::Endurance), 2);
        assert!(!c.player.is_sprinting());
        assert_eq!(c.action_state().to_ascii_lowercase(), "run");
        c.player.stats.set(CharacterStat::Endurance, 0.25001);
        for _ in 0..30 {
            step(&mut c, &mut rand, sprint);
        }
        assert_eq!(c.player.moodles.get_moodle_level(MoodleType::Endurance), 3);
        assert!(!c.player.is_running());
        assert_eq!(c.action_state().to_ascii_lowercase(), "movement");
        let exhausted = c.player.stats.get(CharacterStat::Endurance);
        for _ in 0..90 {
            step(&mut c, &mut rand, LocalPlayerInput::default());
        }
        assert_eq!(c.action_state().to_ascii_lowercase(), "idle");
        assert!(c.player.stats.get(CharacterStat::Endurance) > exhausted);
        assert_eq!(c.player.moodles.get_moodle_level(MoodleType::Endurance), 2);
    }
}
