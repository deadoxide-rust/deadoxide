//! Local human IsoPlayer construction and movement-input stage. The saved IsoPlayer is a separate type.
//! World membership, timed actions, body ticks, collision resolution and animation state enter/exit are
//! separate stages; this module never turns input directly into a fabricated world displacement.
use std::rc::Rc;

use super::action::{action_context::ActionContext, action_group::ActionGroup};
use super::body_damage::body_part::BodyPart;
use super::body_damage::{body_damage::BodyDamage, fitness::Fitness, nutrition::Nutrition};
use super::iso_game_character::{IsoGameCharacterBase, Xp};
use super::moodles::moodles::Moodles;
use super::player_inventory::PlayerInventory;
use super::stats::Stats;
use super::survivor_desc::SurvivorDesc;
use super::traits::character_traits::CharacterTraits;
use crate::java::JavaRandom;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::{
    animation_variable_source::{AnimationVariableSlot, SlotValue},
    i_animation_variable_source::IAnimationVariableSource,
};
use crate::zombie::core::skinnedmodel::animation::animation_player::AnimationPlayer;
use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use crate::zombie::inventory::inventory_item::not_ported;
use crate::zombie::iso::{iso_directions::IsoDirections, vector2::Vector2};
use crate::zombie::scripting::objects::{
    moodle_type::MoodleType, resource_location::ResourceLocation,
};

/// Experience the simulated player gained outside the session: what XP.AddXP tells its Lua events.
#[derive(Clone, Debug, PartialEq)]
pub struct XpNews {
    /// 1 for the first
    pub number: u32,
    pub perk: &'static str,
    pub amount: f32,
    /// the level before and after
    pub levels: (i32, i32),
}

/// Only the identity created by InventoryItemFactory.CreateItem("Base.BareHands"), not a live HandWeapon.
/// Combat and inventory operations on this weapon require the unported HandWeapon implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BareHandsIdentity {
    pub registry_id: i16,
    pub id: i32,
    pub model_index: i32,
}

impl BareHandsIdentity {
    /// RNG-visible subset for a verified plain Base.BareHands script: no entity component, item configurator
    /// or LuaCreate draws. Caller supplies actual registry and effective model-variant count (None if absent).
    /// Item.InstanceItem:1910-1918, InventoryItem.synchWithVisual:2346-2361, InventoryItemFactory:139.
    pub fn create_plain<R: JavaRandom>(
        rand: &mut RandAbstract<R>,
        registry_id: i16,
        model_variants: Option<i32>,
    ) -> Result<Self, String> {
        if registry_id < 0 || model_variants.is_some_and(|n| n < 0) {
            return Err("invalid Base.BareHands registry/model count".into());
        }
        let _outfit_seed = rand.next(i32::MAX);
        let model_index = model_variants.map_or(-1, |n| rand.next(n));
        let id = rand.next(2146250223) + 1233423;
        Ok(Self {
            registry_id,
            id,
            model_index,
        })
    }
}

/// zombie.characters.IsoPlayer(cell, desc, x, y, z), the normal local non-animal constructor.
#[derive(Clone, Debug, Default)]
pub struct LocalPlayerSpawn {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub descriptor: Option<SurvivorDesc>,
    pub last_stand: bool,
}

/// Values after CharacterInputComponent samples the device. A nonzero aim vector is already in world space;
/// move_vector is still in input coordinates. Input permissions are the component's actual flags.
#[derive(Clone, Copy, Debug)]
pub struct LocalPlayerInput {
    pub move_vector: Vector2,
    /// IsoPlayer.getAimVector: normalized mouse-reticle minus aim-origin in
    /// world XY; zero when effective aim is not down. No ballistic pitch.
    pub aim_vector: Vector2,
    pub run_button: bool,
    pub sprint_button: bool,
    /// CharacterInputComponent.isCrouchButtonDown, not the toggled state.
    pub crouch_button: bool,
    /// Sampled CharacterInputComponent.isAnyAimKeyDown, after the input
    /// layer's hold/toggle semantics, rather than a raw mouse button.
    pub aim_button: bool,
    pub allow_run: bool,
    pub allow_sprint: bool,
    pub gamepad: bool,
    pub previous_run_button: bool,
    pub double_tap_jog: bool,
    pub animation_ready: bool,
    pub rendered_angle: Option<f32>,
    pub attack_pressed: bool,
    /// CharacterInputComponent.isMeleeButtonDown (held Space).
    pub melee_pressed: bool,
    pub interact_pressed: bool,
}

impl Default for LocalPlayerInput {
    fn default() -> Self {
        Self {
            move_vector: Vector2::default(),
            aim_vector: Vector2::default(),
            run_button: false,
            sprint_button: false,
            crouch_button: false,
            aim_button: false,
            allow_run: true,
            allow_sprint: true,
            gamepad: false,
            previous_run_button: false,
            double_tap_jog: false,
            animation_ready: false,
            rendered_angle: None,
            attack_pressed: false,
            melee_pressed: false,
            interact_pressed: false,
        }
    }
}

impl LocalPlayerInput {
    /// zombie.characters.component.CharacterInputComponent.getInputMoveVector (keyboard). Opposing buttons use forward/left priority.
    /// The 1.95/2.0 magnitude is an input rate, not a world movement speed.
    pub fn keyboard_move_vector(
        forward: bool,
        backward: bool,
        left: bool,
        right: bool,
        run: bool,
        allow_run: bool,
    ) -> Vector2 {
        let x = if left {
            -1.0
        } else if right {
            1.0
        } else {
            0.0
        };
        let y = if forward {
            -1.0
        } else if backward {
            1.0
        } else {
            0.0
        };
        let mut result = Vector2::new(x, y);
        result.set_length(if run && allow_run { 2.0 } else { 1.95 });
        result
    }
}

/// Actual queries of IsoPlayer.updateFootInjuries, sampled on the current
/// square before scene collision. This controlled slice has no invulnerability
/// or vehicle seating. A broken shoe is equivalent to no shoe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FootInjuryInputs {
    pub barefoot: bool,
    pub broken_glass: bool,
    /// 2: blends_natural_01 floor and zone type endsWith("Forest");
    /// 1: non-natural named floor and no building; 0: all other cases.
    pub terrain_modifier: u8,
    /// PerformanceSettings.getLockFPS(), not the measured frame rate.
    pub lock_fps: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MovementStage {
    FootInjuries,
    Separate,
}

/// External queries of calculateBaseSpeed/calculateWalkSpeed. Callers must supply the actual resolved values;
/// Default describes an uninjured, unencumbered player on an ordinary indoor square with no equipment penalty.
/// The movement-only API requires no RNG-bearing foot-injury branch.
#[derive(Clone, Debug)]
pub struct MovementRateInputs {
    /// (HasInjury(), bandaged()) in Torso_Upper, Torso_Lower, Head, Neck order.
    pub torso_injuries: [(bool, bool); 4],
    pub upper_leg_additional_pain: f32,
    pub foot_injury_speed: f32,
    pub run_speed_modifier: f32,
    pub walk_speed_modifier: f32,
    /// Each calcRunSpeedModByBag result in worn, primary, secondary order.
    pub bag_speed_modifiers: Vec<f32>,
    pub outside: bool,
    /// IsoGridSquare.getRoom() != null, distinct from !isOutside(). Used by the footstep handler.
    pub in_room: bool,
    pub natural_floor: bool,
    pub wet_ground: f32,
    pub sand: bool,
    /// Actual IsoGameCharacter.isInTrees()/isInTreesNoBush() terrain facts.
    pub in_trees: bool,
    pub in_trees_no_bush: bool,
    pub tree_slow_factor: Option<f32>,
    /// Actual collapsed fence on current square, not a generic blocked tile.
    pub sprint_obstacle: bool,
    pub foot_injury_update_required: bool,
    pub foot_injury: Option<FootInjuryInputs>,
    /// Resident floor facts for IsoGameCharacter.updateFalling.
    pub fall_floor: Option<super::player_gravity::FallFloorInputs>,
    pub rope_here: bool,
    pub rope_zombie_penalty: f32,
    pub tutorial: bool,
    pub equipped_no_sprint: bool,
    pub near_wall_crouching: bool,
    pub wind_speed: f32,
    pub wind_force: f32,
}

impl Default for MovementRateInputs {
    fn default() -> Self {
        Self {
            torso_injuries: [(false, false); 4],
            upper_leg_additional_pain: 0.0,
            foot_injury_speed: 0.0,
            run_speed_modifier: 1.0,
            walk_speed_modifier: 1.0,
            bag_speed_modifiers: Vec::new(),
            outside: false,
            in_room: false,
            natural_floor: false,
            wet_ground: 0.0,
            sand: false,
            in_trees: false,
            in_trees_no_bush: false,
            tree_slow_factor: None,
            sprint_obstacle: false,
            foot_injury_update_required: false,
            foot_injury: None,
            fall_floor: None,
            rope_here: false,
            rope_zombie_penalty: 0.0,
            tutorial: false,
            equipped_no_sprint: false,
            near_wall_crouching: false,
            wind_speed: 0.0,
            wind_force: 0.0,
        }
    }
}

impl MovementRateInputs {
    /// Resolve the actual body queries used by calculateBaseSpeed/getFootInjurySpeedModifier instead
    /// of passing a healthy-body default for an injured player. Uses BodyPart's constructor speed
    /// modifiers; mod/script changes to those otherwise unported fields require explicit inputs.
    pub fn with_body(mut self, body: &BodyDamage) -> Result<Self, String> {
        if body.body_parts.len() != 17
            || body
                .body_parts
                .iter()
                .enumerate()
                .any(|(i, p)| p.index != i as i32)
        {
            return Err("invalid BodyDamage part ordering".into());
        }
        for (i, slot) in self.torso_injuries.iter_mut().enumerate() {
            let p = &body.body_parts[6 + i];
            *slot = (has_injury(p), p.bandaged);
        }
        self.upper_leg_additional_pain = body.body_parts[11].get_additional_pain(true);
        let mut left = 0.0f32;
        let mut right = 0.0f32;
        // Java's loop starts with Groin on the "left"; it toggles after every part, including Groin.
        for (i, p) in body.body_parts[10..].iter().enumerate() {
            let speed = injury_speed(p);
            if i % 2 == 0 {
                left += speed;
            } else {
                right += speed;
            }
        }
        self.foot_injury_speed = if left > right {
            -(left + right)
        } else {
            left + right
        };
        Ok(self)
    }
}

/// zombie.characters.BodyDamage.BodyPart.HasInjury:520-531.
pub(super) fn has_injury(p: &BodyPart) -> bool {
    p.bitten
        || p.scratched
        || p.deep_wounded
        || p.bleeding
        || p.bite_time > 0.0
        || p.scratch_time > 0.0
        || p.cut_time > 0.0
        || p.fracture_time > 0.0
        || p.have_bullet
        || p.burn_time > 0.0
}

/// zombie.characters.IsoGameCharacter.calcFractureInjurySpeed:9766-9782.
fn fracture_injury_speed(p: &BodyPart) -> f32 {
    let mut result = 0.4f32;
    if p.fracture_time > 10.0 {
        result = 0.7;
    }
    if p.fracture_time > 20.0 {
        result = 1.0;
    }
    if p.splint_factor > 0.0 {
        result -= 0.2;
        result -= (p.splint_factor / 10.0).min(0.8);
    }
    result.max(0.0)
}

/// zombie.characters.IsoGameCharacter.calculateInjurySpeed:9704-9764 (doPain=false, Groin through Foot_R).
fn injury_speed(p: &BodyPart) -> f32 {
    let foot = p.index == 15 || p.index == 16;
    // BodyPart constructor:103-125.
    let (scratch, cut, burn, deep) = if foot {
        (35.0, 45.0, 10.0, 15.0)
    } else {
        (45.0, 55.0, 15.0, 20.0)
    };
    let mut result = 0.0f32;
    if foot
        && (p.burn_time > 5.0
            || p.stitch_time > 0.0
            || p.bite_time > 0.0
            || p.deep_wounded
            || p.splint
            || p.fracture_time > 0.0
            || p.have_glass)
    {
        result = 1.0;
        if p.stitch_time > 0.0 {
            result = 0.7;
        }
        if p.bandaged {
            result *= 0.7;
        }
        if p.fracture_time > 0.0 {
            result = fracture_injury_speed(p);
        }
    }
    if p.have_bullet {
        return 1.0;
    }
    if p.scratch_time > 2.0
        || p.cut_time > 5.0
        || p.burn_time > 0.0
        || p.deep_wound_time > 0.0
        || p.splint
        || p.fracture_time > 0.0
        || p.bite_time > 0.0
    {
        result += p.scratch_time / scratch
            + p.cut_time / cut
            + p.burn_time / burn
            + p.deep_wound_time / deep;
        result += p.bite_time / 20.0;
        if p.bandaged {
            result /= 2.0;
        }
        if p.fracture_time > 0.0 {
            result = fracture_injury_speed(p);
        }
    }
    result
}

/// zombie.characters.IsoPlayer.MoveVars, before playerMoveDir is rescaled to currentSpeed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveVars {
    pub move_x: f32,
    pub move_y: f32,
    pub strafe_x: f32,
    pub strafe_y: f32,
    pub new_facing: IsoDirections,
}

/// zombie.characters.IsoPlayer.InputState's non-combat fields after UpdateInputState.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampledInputState {
    pub movement_rate: f32,
    pub sprinting: bool,
    pub aiming: bool,
    pub charging: bool,
}

/// Runtime state, not a save DTO. It intentionally exposes explicit stages instead of claiming a complete update.
pub struct LocalPlayer {
    pub base: IsoGameCharacterBase,
    pub bare_hands: BareHandsIdentity,
    pub stats: Stats,
    pub body_damage: BodyDamage,
    pub moodles: Moodles,
    pub nutrition: Nutrition,
    /// `characterActions.getFirst().caloriesModifier`, of the session's timed action; None without one
    pub action_calories_modifier: Option<f32>,
    pub effects: super::live_body::MedicineEffects,
    pub sleep: super::live_body::SleepState,
    /// the clothes and what the hands hold, as the owner of the inventory tells them
    pub worn: super::clothing_wetness::Worn,
    /// how many tissues the player has sneezed into: the owner of the inventory uses them up
    pub tissues_used: u32,
    /// the last experience `award_combat_xp` gave, oldest first: the session's Lua hears of it
    pub xp_news: Vec<XpNews>,
    /// What the session's player holds, and what this one did with it (`held_items`)
    pub hands: super::held_items::HeldHands,
    pub combat_news: Vec<super::held_items::CombatNews>,
    pub fitness: Fitness,
    pub traits: CharacterTraits,
    pub xp: Xp,
    pub inventory: PlayerInventory,
    pub max_weight: i32,
    pub action_context: ActionContext,
    pub speak_colour: [i32; 4],
    pub max_weight_delta: f32,
    pub voice_type: i32,
    pub voice_pitch: f32,
    pub next_x: f32,
    pub next_y: f32,
    pub last_x: f32,
    pub last_y: f32,
    pub last_z: f32,
    /// Resolved by the cell owner, never synthesized from coordinates.
    pub current_square: Option<(i32, i32, i32)>,
    pub player_move_dir: Vector2,
    pub movement_last_frame: Vector2,
    pub last_angle: Vector2,
    pub auto_walk_direction: Vector2,
    pub just_moved: bool,
    pub player_moving: bool,
    /// zombie.characters.IsoGameCharacter.bMoving is distinct from IsoPlayer.isMoving.
    pub moving: bool,
    pub pressed_movement: Option<bool>,
    pub pressed_run_button: Option<bool>,
    pub running: bool,
    pub sprinting: bool,
    pub aiming: bool,
    pub sneaking: bool,
    pub near_wall_crouching: bool,
    previous_crouch_button: bool,
    pub walking: bool,
    pub waiting: bool,
    pub current_speed: f32,
    pub running_time: f32,
    pub been_moving_for: f32,
    pub been_sprinting_for: f32,
    pub dirty_recalc_grid_stack_time: f32,
    pub slow_timer: f32,
    pub slow_factor: f32,
    pub closest_zombie: f32,
    pub walk_speed: f32,
    pub in_trees_no_bush: bool,
    pub walk_speed_trees: Option<f32>,
    pub tree_trip_pending: bool,
    pub run_speed: f32,
    pub walk_injury: f32,
    pub foot_injury_timer: f32,
    pub idle_speed: f32,
    pub full_speed_mod: f32,
    pub sneak_limp_speed_scale: f32,
    pub strafe_speed: f32,
    pub strafe_speed_set: bool,
    pub delta_x: f32,
    pub delta_y: f32,
    pub ip_x: f32,
    pub ip_y: f32,
    pub wind_speed: f32,
    pub wind_force: f32,
    pub allow_sprint: bool,
    pub can_sprint_equipment: bool,
    pub tutorial: bool,
    pub force_aim: bool,
    pub force_run: bool,
    pub force_sprint: bool,
    pub pressed_run: bool,
    pub pressed_run_timer: f32,
    pub input_sprinting: bool,
    pub charge_time: f32,
    pub use_charge_time: f32,
    pub charging: bool,
    pub charging_lt: bool,
    pub block_movement: bool,
    pub asleep: bool,
    pub ignore_movement: bool,
    pub on_floor: bool,
    pub has_path: bool,
    pub in_vehicle: bool,
    pub timed_action_active: bool,
    pub auto_walk: bool,
    pub animating_backwards: bool,
    pub fall_time: f32,
    pub falling: bool,
    pub last_fall_speed: f32,
    pub fall_min_z: i32,
    pub is_on_ground: bool,
    pub grappling: bool,
    pub moodle_cant_sprint: bool,
    pub animation_updating_this_frame: bool,
    pub deferred_movement_enabled: bool,
}

impl LocalPlayer {
    /// zombie.characters.IsoGameCharacter:768-833 -> IsoLivingCharacter:17,22-29 -> IsoPlayer:612-688.
    /// This constructor supports a dress-free human; the visual callback must resolve the descriptor's lazy
    /// HumanVisual getters (including their OutfitRNG effects) and reject unsupported clothes. The event callback
    /// runs at the exact OnCreateLivingCharacter position and may mutate traits. Register cell membership and
    /// initialize the real player action group with initialize_action_group before running a whole game tick.
    /// The callbacks share the caller's Rand, rather than inventing/skipping unknown RNG draws.
    pub fn new<R: JavaRandom>(
        rand: &mut RandAbstract<R>,
        spawn: LocalPlayerSpawn,
        descriptor_id_count: &mut i32,
        bare_hands_factory: impl FnOnce(&mut RandAbstract<R>) -> Result<BareHandsIdentity, String>,
        resolve_visual: impl FnOnce(
            &mut RandAbstract<R>,
            &mut SurvivorDesc,
        ) -> Result<HumanVisual, String>,
        on_create: impl FnOnce(&mut LocalPlayer, &mut RandAbstract<R>) -> Result<(), String>,
    ) -> Result<Self, String> {
        let stats = Stats::default();
        let body_damage = BodyDamage::new(true);
        let moodles = Moodles::new();
        let xp = Xp::default();
        let mut base =
            IsoGameCharacterBase::new(rand, spawn.x as f32, spawn.y as f32, spawn.z as f32);
        // The zombie subset of the shared constructor sets health to 0; Java's human field initializer is 1.
        base.health = 1.0;
        let bare_hands = bare_hands_factory(rand)?;
        base.set_forward_iso_direction(IsoDirections::W)?;
        let nutrition = Nutrition::new();
        let fitness = Fitness::default();
        let mut descriptor = spawn
            .descriptor
            .unwrap_or_else(|| SurvivorDesc::new(descriptor_id_count, rand));
        let female = descriptor.female;
        base.human_visual = resolve_visual(rand, &mut descriptor)?;
        base.descriptor = Some(descriptor);
        base.set_female(female);
        let mut player = Self {
            base,
            bare_hands,
            stats,
            body_damage,
            moodles,
            nutrition,
            action_calories_modifier: None,
            effects: Default::default(),
            sleep: Default::default(),
            worn: Default::default(),
            tissues_used: 0,
            xp_news: Vec::new(),
            hands: [None, None],
            combat_news: Vec::new(),
            fitness,
            xp,
            traits: CharacterTraits::default(),
            inventory: PlayerInventory::new(0),
            max_weight: 8,
            action_context: ActionContext::new(),
            speak_colour: [255; 4],
            max_weight_delta: 1.0,
            voice_type: 0,
            voice_pitch: 0.0,
            next_x: spawn.x as f32,
            next_y: spawn.y as f32,
            last_x: spawn.x as f32,
            last_y: spawn.y as f32,
            last_z: 0.0,
            current_square: None,
            player_move_dir: Vector2::default(),
            movement_last_frame: Vector2::default(),
            last_angle: Vector2::default(),
            auto_walk_direction: Vector2::default(),
            just_moved: false,
            player_moving: false,
            moving: false,
            pressed_movement: None,
            pressed_run_button: None,
            running: false,
            sprinting: false,
            aiming: false,
            sneaking: false,
            near_wall_crouching: false,
            previous_crouch_button: false,
            walking: false,
            waiting: true,
            current_speed: 0.0,
            running_time: 0.0,
            been_moving_for: 0.0,
            been_sprinting_for: 0.0,
            dirty_recalc_grid_stack_time: 10.0,
            slow_timer: 0.0,
            slow_factor: 0.0,
            closest_zombie: 1000000.0,
            walk_speed: 0.0,
            in_trees_no_bush: false,
            walk_speed_trees: None,
            tree_trip_pending: false,
            run_speed: 0.0,
            walk_injury: 0.0,
            foot_injury_timer: 0.0,
            idle_speed: 0.0,
            full_speed_mod: 1.0,
            sneak_limp_speed_scale: 1.0,
            strafe_speed: 0.0,
            strafe_speed_set: false,
            delta_x: 0.0,
            delta_y: 0.0,
            ip_x: 0.0,
            ip_y: 0.0,
            wind_speed: 0.0,
            wind_force: 0.0,
            allow_sprint: true,
            can_sprint_equipment: true,
            tutorial: false,
            force_aim: false,
            force_run: false,
            force_sprint: false,
            pressed_run: false,
            pressed_run_timer: 0.0,
            input_sprinting: false,
            charge_time: 0.0,
            use_charge_time: 0.0,
            charging: false,
            charging_lt: false,
            block_movement: false,
            asleep: false,
            ignore_movement: false,
            on_floor: false,
            has_path: false,
            in_vehicle: false,
            timed_action_active: false,
            auto_walk: false,
            animating_backwards: false,
            fall_time: 0.0,
            falling: false,
            last_fall_speed: 0.0,
            fall_min_z: 0,
            is_on_ground: true,
            grappling: false,
            moodle_cant_sprint: false,
            animation_updating_this_frame: true,
            deferred_movement_enabled: true,
        };
        on_create(&mut player, rand)?;
        player.speak_colour = [
            rand.next(135) + 120,
            rand.next(135) + 120,
            rand.next(135) + 120,
            255,
        ];
        if spawn.last_stand {
            player.traits.set(ResourceLocation::of("strong")?, true);
        }
        player.max_weight_delta = if player.has_trait("strong") {
            1.5
        } else if player.has_trait("weak") {
            0.75
        } else if player.has_trait("feeble") {
            0.9
        } else if player.has_trait("stout") {
            1.25
        } else {
            1.0
        };
        let desc = player
            .base
            .descriptor
            .as_ref()
            .ok_or("OnCreateLivingCharacter removed descriptor")?;
        player.voice_type = desc.voice_type;
        player.voice_pitch = desc.voice_pitch;
        Ok(player)
    }

    /// zombie.characters.IsoPlayer:679. AI state enter/exit callbacks remain separate; do not mistake group setup for full state machine.
    pub fn initialize_action_group(&mut self, group: Rc<ActionGroup>) -> Result<(), String> {
        if !group.name.eq_ignore_ascii_case("player") || group.get_initial_state_index().is_none() {
            return Err("expected loaded player action group with initial state".into());
        }
        self.action_context.set_group(group);
        Ok(())
    }

    pub fn has_trait(&self, name: &str) -> bool {
        ResourceLocation::of(name).is_ok_and(|id| self.traits.get(&id))
    }

    pub fn perk_level(&self, name: &str) -> i32 {
        self.xp
            .perk_list
            .iter()
            .find(|(id, _)| id == name)
            .map_or(0, |(_, level)| *level)
    }

    /// Local XP.AddXP, boosted single-player path. Presentation and Lua
    /// notifications are separate from the native saved perk mutation.
    /// Source: IsoGameCharacter.XP.AddXP and Nutrition.canAddFitnessXp.
    pub fn award_combat_xp(
        &mut self,
        name: &str,
        mut amount: f32,
        sandbox: &crate::zombie::sandbox_options::SandboxOptions,
    ) -> Result<(), String> {
        use super::stats::CharacterStat;
        use crate::zombie::sandbox_options::Value;
        if self.asleep {
            return Ok(());
        }
        let perk = super::skills::perk_factory::INIT
            .iter()
            .find(|p| p.perk == name)
            .ok_or_else(|| format!("unknown combat XP perk {name}"))?;
        if !amount.is_finite() || amount < 0.0 {
            return Err("invalid combat XP award".into());
        }
        let level = self.perk_level(name);
        if name == "Fitness" {
            let severe = ["Emaciated", "Obese", "Very Underweight"]
                .iter()
                .any(|t| self.has_trait(t));
            if (level >= 9 && (severe || self.has_trait("Overweight"))) || (level >= 6 && severe) {
                return Ok(());
            }
        }
        if name == "Strength" {
            let protein = self.nutrition.proteins;
            if protein > 50.0 && protein < 300.0 {
                amount *= 1.5;
            }
            if protein < -300.0 {
                amount *= 0.7;
            }
        }
        let thresholds = perk.xp.map(|v| (v as f32 * 1.5) as i32);
        let threshold =
            |n: i32| thresholds.iter().take(n.clamp(0, 10) as usize).sum::<i32>() as f32;
        let old = self.xp.xp_map.get(name).copied().unwrap_or(0.0);
        if !(0..=10).contains(&level)
            || !old.is_finite()
            || old < threshold(level)
            || old > threshold(10)
            || (level < 10 && old >= threshold(level + 1))
            || self.xp.perk_list.iter().filter(|(n, _)| n == name).count() > 1
        {
            return Err(format!("inconsistent native {name} XP or level"));
        }
        if old >= threshold(10) {
            return Ok(());
        }
        let physical = matches!(name, "Fitness" | "Strength");
        let no_reduction = physical || name == "Sprinting";
        let boost = self
            .base
            .descriptor
            .as_ref()
            .ok_or("missing XP descriptor")?
            .xp_boosts
            .iter()
            .find(|(n, _)| n == name)
            .map_or(0, |(_, v)| *v);
        let mut modifier = match boost {
            0 if !no_reduction => 0.25,
            1 if name == "Sprinting" => 1.25,
            2 if !physical => 1.33,
            3.. if !physical => 1.66,
            _ => 1.0,
        };
        if !physical && self.has_trait("FastLearner") {
            modifier *= 1.3;
        }
        if !no_reduction && self.has_trait("SlowLearner") {
            modifier *= 0.7;
        }
        if matches!(
            name,
            "Axe" | "Blunt" | "SmallBlunt" | "LongBlade" | "SmallBlade" | "Spear" | "Aiming"
        ) && self.has_trait("Pacifist")
        {
            modifier *= 0.75;
        }
        if perk.parent == "Crafting" && self.has_trait("Crafty") {
            modifier *= 1.3;
        }
        amount *= modifier;
        if let Some(book) = self.xp.xp_map_multiplier.get(name) {
            if book.multiplier > 1.0 {
                amount *= book.multiplier;
            }
        }
        let option = match sandbox.get("MultiplierConfig.GlobalToggle") {
            Some(Value::Boolean(true)) => "MultiplierConfig.Global".to_string(),
            Some(Value::Boolean(false)) => format!("MultiplierConfig.{name}"),
            _ => return Err("missing original XP multiplier toggle".into()),
        };
        let Some(Value::Double(multiplier)) = sandbox.get(&option) else {
            return Err(format!("missing original XP multiplier {option}"));
        };
        amount *= *multiplier as f32;
        if !amount.is_finite() || amount < 0.0 {
            return Err("invalid boosted XP award".into());
        }
        let next = (old + amount).min(threshold(10));
        self.xp.xp_map.insert(name.into(), next);
        if self.xp.xp_map_multiplier.get(name).is_some_and(|book| {
            old < threshold(book.max_level) && next >= threshold(book.max_level)
        }) {
            self.xp.xp_map_multiplier.remove(name);
        }
        let mut next_level = level;
        while next_level < 10
            && old < threshold(next_level + 1)
            && next >= threshold(next_level + 1)
        {
            next_level += 1;
        }
        if next_level != level {
            if let Some((_, v)) = self.xp.perk_list.iter_mut().find(|(n, _)| n == name) {
                *v = next_level;
            } else {
                self.xp.perk_list.push((name.into(), next_level));
            }
        }
        if name == "Fitness" {
            self.stats
                .set(CharacterStat::Fitness, next_level as f32 / 5.0 - 1.0);
        }
        // the events AddXP and LevelPerk run in the session, some frames later at most
        if self.xp_news.len() == 64 {
            self.xp_news.remove(0);
        }
        let max = threshold(10);
        self.xp_news.push(XpNews {
            number: self.xp_news.last().map_or(0, |n| n.number) + 1,
            perk: perk.perk,
            amount: if old + amount > max {
                max - old
            } else {
                amount
            },
            levels: (level, next_level),
        });
        Ok(())
    }

    /// Fresh neutral local character creation, after the constructor and
    /// before gameplay. IsoWorld creates IsoPlayer then calls applyTraits;
    /// IsoGameCharacter.applyTraits starts Fitness/Strength at five even
    /// when there are no trait/profession bonuses. Keep the constructor and
    /// saved-character decoding separate. This does not dispatch LevelPerk
    /// Lua events or implement arbitrary profession/trait creation.
    pub fn initialize_neutral_perks(&mut self) -> Result<(), String> {
        let desc = self
            .base
            .descriptor
            .as_mut()
            .ok_or("missing fresh descriptor")?;
        if !desc.xp_boosts.is_empty()
            || !self.xp.perk_list.is_empty()
            || !self.xp.xp_map.is_empty()
            || !["", super::survivor_desc::UNEMPLOYED].contains(&desc.profession.as_str())
        {
            return Err(
                "neutral perk initialization requires an uninitialized neutral character".into(),
            );
        }
        self.initialize_starting_perks(&[])
    }

    /// zombie.characters.IsoGameCharacter.applyTraits: initial levels, XP and descriptor boosts.
    /// LevelPerk events and nutrition are not dispatched here.
    pub fn initialize_starting_perks(&mut self, traits: &[(String, i32)]) -> Result<(), String> {
        let desc = self
            .base
            .descriptor
            .as_mut()
            .ok_or("missing fresh descriptor")?;
        if !self.xp.perk_list.is_empty() || !self.xp.xp_map.is_empty() {
            return Err("already initialized perks".into());
        }
        let mut levels = vec![("Fitness".to_string(), 5i32), ("Strength".to_string(), 5)];
        for (name, value) in traits.iter().chain(&desc.xp_boosts) {
            if let Some((_, level)) = levels.iter_mut().find(|(key, _)| key == name) {
                *level += value;
            } else {
                levels.push((name.clone(), *value));
            }
        }
        let mut boosts = Vec::new();
        for (name, level) in levels {
            let level = level.clamp(0, 10);
            let perk = super::skills::perk_factory::INIT
                .iter()
                .find(|p| p.perk == name)
                .ok_or_else(|| format!("unknown starting perk {name}"))?;
            let xp = perk
                .xp
                .iter()
                .take(level as usize)
                .map(|v| (*v as f32 * 1.5) as i32)
                .sum::<i32>();
            if level > 0 {
                self.xp.perk_list.push((name.clone(), level));
            }
            self.xp.xp_map.insert(name.clone(), xp as f32);
            boosts.push((name, level.min(3)));
        }
        desc.xp_boosts = boosts;
        self.update_carry_strength();
        Ok(())
    }

    pub fn is_dead(&self) -> bool {
        self.base.health <= 0.0 || self.body_damage.overall_body_health <= 0.0
    }

    pub fn is_falling(&self) -> bool {
        (self.falling
            || self.last_fall_speed > super::player_landing::iso_impact_speed_from_height(0.35))
            && self.base.moving.z > self.fall_min_z as f32
    }

    pub fn is_running(&self) -> bool {
        self.running && self.moodles.get_moodle_level(MoodleType::Endurance) < 3
    }

    pub fn can_sprint(&self) -> bool {
        self.allow_sprint
            && (self.tutorial
                || (self.can_sprint_equipment
                    && self.moodles.get_moodle_level(MoodleType::Endurance) < 2))
    }

    pub fn is_sprinting(&self) -> bool {
        self.sprinting && self.can_sprint()
    }

    /// CharacterInputComponent.toggleCrouch (TimedInputHandler) and
    /// IsoPlayer.updateSneakKey. Keyboard presses toggle once; holding or
    /// releasing the key does not toggle. Returns the original pressed edge.
    pub fn update_sneak_key(&mut self, crouch_down: bool) -> bool {
        let pressed = crouch_down && !self.previous_crouch_button;
        if pressed {
            self.sneaking = !self.sneaking;
        }
        self.previous_crouch_button = crouch_down;
        pressed
    }

    /// zombie.iso.IsoMovingObject.preupdate, IsoGameCharacter.updateAnimationTimeDelta.
    /// zombie.characters.IsoPlayer never skips invisible animation frames (IsoPlayer:8412).
    pub fn preupdate(&mut self) {
        self.next_x = self.base.moving.x;
        self.next_y = self.base.moving.y;
        self.animation_updating_this_frame = true;
    }

    /// zombie.characters.IsoPlayer.updateInternal2:2121-2125, before doDeferredMovement. The animation player has accumulated
    /// this root movement in the previous postupdate.
    pub fn update_running_time(&mut self, anim: &mut AnimationPlayer, thirty_fps_multiplier: f32) {
        if (self.is_running() || self.is_sprinting())
            && anim.get_deferred_movement(false).get_length_squared() > 0.0
        {
            self.running_time += thirty_fps_multiplier;
        } else {
            self.running_time = 0.0;
        }
    }

    /// zombie.characters.IsoGameCharacter.doDeferredMovement:1575-1647, local no-path/no-grapple branch.
    /// This returns the real root displacement for the world mover, which owns collision/next/current square.
    /// Call once per update, before reading this frame's movement input. No velocity fallback.
    pub fn consume_deferred_movement(&mut self, anim: &mut AnimationPlayer) -> Vector2 {
        if !self.animation_updating_this_frame {
            return Vector2::default();
        }
        let movement = anim.get_deferred_movement(true);
        if self.deferred_movement_enabled {
            movement
        } else {
            Vector2::default()
        }
    }

    /// Checked local no-path/no-grapple branch. Use this before the world mover in a runtime tick.
    pub fn try_consume_deferred_movement(
        &mut self,
        anim: &mut AnimationPlayer,
    ) -> Result<Vector2, String> {
        if self.has_path || self.in_vehicle || self.is_dead() {
            return Err(not_ported(
                "IsoGameCharacter.doDeferredMovement path/vehicle/dead branch",
            ));
        }
        Ok(self.consume_deferred_movement(anim))
    }

    /// zombie.characters.IsoGameCharacter.updateInternal:8914-8916 and 9070-9072, before movement postupdate.
    pub fn update_last_position(&mut self) {
        self.last_x = self.base.moving.x;
        self.last_y = self.base.moving.y;
        self.last_z = self.base.moving.z;
    }

    /// Update the coordinates after the caller runs the world's IsoMovingObject collision/postupdate stages.
    /// The supplied square is the actual resolved square, not a second collision approximation.
    pub fn set_resolved_position(
        &mut self,
        x: f32,
        y: f32,
        z: f32,
        square: Option<(i32, i32, i32)>,
    ) {
        self.base.moving.x = x;
        self.base.moving.y = y;
        self.base.moving.z = z;
        self.next_x = x;
        self.next_y = y;
        self.current_square = square;
    }

    /// zombie.characters.BodyDamage.BodyDamage.UpdateStrength and IsoGameCharacter.getWeightMod.
    /// The live inventory slice runs after moodles, like the base body update.
    pub fn update_carry_strength(&mut self) {
        let lvl = |t| self.moodles.get_moodle_level(t);
        let mut reducers = 0;
        for t in [MoodleType::Hungry, MoodleType::Thirst] {
            reducers += match lvl(t) {
                2 => 1,
                3 | 4 => 2,
                _ => 0,
            };
        }
        for t in [MoodleType::Sick, MoodleType::Injured] {
            reducers += match lvl(t) {
                2 => 1,
                3 => 2,
                4 => 3,
                _ => 0,
            };
        }
        if matches!(lvl(MoodleType::Bleeding), 2..=4) {
            reducers += 1;
        }
        let weight_mod = match self.perk_level("Strength") {
            1 => 0.9f32,
            2 => 1.07,
            3 => 1.24,
            4 => 1.41,
            5 => 1.58,
            6 => 1.75,
            7 => 1.92,
            8 => 2.09,
            9 => 2.26,
            10 => 2.5,
            _ => 0.8,
        };
        self.max_weight = (((8.0f32 * weight_mod) as i32 - reducers).max(0) as f32
            * self.max_weight_delta) as i32;
    }

    /// zombie.characters.IsoGameCharacter.calculateBaseSpeed and calculateWalkSpeed:9536-9590,9797-9854; calculateIdleSpeed:9531.
    /// Only speed math: the caller resolves injury/equipment/world queries and handles foot-damage side effects.
    pub fn update_movement_rates(&mut self, r: &MovementRateInputs) -> Result<(), String> {
        if r.foot_injury_update_required {
            return Err(not_ported(
                "IsoPlayer.updateFootInjuries (world damage/RNG)",
            ));
        }
        let endurance = self.moodles.get_moodle_level(MoodleType::Endurance);
        let heavy_load = self.moodles.get_moodle_level(MoodleType::HeavyLoad);
        let panic = self.moodles.get_moodle_level(MoodleType::Panic);
        let mut walk = 0.8f32;
        walk -= endurance as f32 * 0.15;
        walk -= heavy_load as f32 * 0.15;
        if panic >= 3 && self.has_trait("AdrenalineJunkie") {
            walk += (panic + 1) as f32 / 20.0;
        }
        for (injured, bandaged) in r.torso_injuries {
            if injured {
                walk -= 0.1;
            }
            if bandaged {
                walk += 0.05;
            }
        }
        if r.upper_leg_additional_pain > 20.0 {
            walk -= (r.upper_leg_additional_pain - 20.0) / 100.0;
        }
        let mut bag = 1.0f32;
        for v in &r.bag_speed_modifiers {
            bag += *v;
        }
        if r.outside {
            if r.natural_floor {
                walk -= r.wet_ground * 0.25;
            }
            if r.sand {
                walk -= 0.05;
            }
        }
        self.full_speed_mod = r.run_speed_modifier + (bag - 1.0);
        walk *= 1.0 - (1.0 - self.full_speed_mod).abs() / 2.0;
        self.walk_injury = r.foot_injury_speed;
        let run_or_sprint = self.is_running() || self.is_sprinting();
        let mut run = walk - 0.15;
        run *= self.full_speed_mod;
        run += self.perk_level("Sprinting") as f32 / 20.0;
        run -= (self.walk_injury / 1.5).abs();
        if r.tutorial {
            run = run.max(1.0);
        }
        self.sneak_limp_speed_scale = 1.0;
        if self.walk_injury.abs() > 0.1 {
            if !run_or_sprint && self.sneaking {
                self.sneak_limp_speed_scale = if r.near_wall_crouching { 0.45 } else { 0.6 };
            }
        } else {
            walk *= r.walk_speed_modifier;
        }
        if self.slow_factor > 0.0 {
            walk *= 0.05;
            run *= 0.05;
        }
        walk = walk.min(1.0);
        run = run.min(1.0);
        if self.body_damage.thermoregulator.is_some() {
            let modifier =
                super::body_damage::thermoregulator::Thermoregulator::get_movement_modifier(
                    self.moodles.get_moodle_level(MoodleType::Hypothermia),
                    self.moodles.get_moodle_level(MoodleType::Hyperthermia),
                );
            walk *= modifier;
            run *= modifier;
        }
        if self.aiming {
            let mut strafe = (0.9 + self.perk_level("Nimble") as f32 / 10.0).min(1.5);
            strafe *= ((if run_or_sprint { run } else { walk }) * 2.5).min(1.0);
            self.strafe_speed = strafe.max(0.48) * 0.8;
            self.strafe_speed_set = true;
        }
        if let Some(factor) = r.tree_slow_factor.filter(|_| r.in_trees_no_bush) {
            walk *= factor;
            run *= factor;
        }
        self.walk_speed = if run_or_sprint { run } else { walk };
        self.run_speed = run;
        self.idle_speed = 0.01 + endurance as f32 * 2.5 / 10.0;
        Ok(())
    }

    /// IsoPlayer.updateFootInjuries, local single-player branch. Movement
    /// flags must be those at updateMovementRates (walking from last tick,
    /// running/sprinting just sampled), not the post-movement flags.
    pub fn update_foot_injuries<R: JavaRandom>(
        &mut self,
        facts: FootInjuryInputs,
        thirty_fps_multiplier: f32,
        severity: i32,
        rand: &mut RandAbstract<R>,
    ) -> Result<(), String> {
        if facts.terrain_modifier > 2
            || facts.lock_fps <= 0
            || !thirty_fps_multiplier.is_finite()
            || thirty_fps_multiplier < 0.0
            || !self.foot_injury_timer.is_finite()
        {
            return Err("invalid original foot injury inputs".into());
        }
        if self.in_vehicle {
            return Err(not_ported("foot injuries in vehicle"));
        }
        if !facts.barefoot || self.current_square.is_none() {
            return Ok(());
        }
        let fast = self.has_trait("FastHealer");
        let slow = self.has_trait("SlowHealer");
        if facts.broken_glass {
            self.body_damage
                .generate_foot_glass_injury(rand, fast, slow, severity)?;
        }
        // possiblyPlayVoiceSound has no Rand draw in the dummy vocal emitter.
        let modifier = i32::from(facts.terrain_modifier);
        if modifier == 0 {
            return Ok(());
        }
        let m = thirty_fps_multiplier * 2.0;
        if self.walking && !self.is_running() && !self.is_sprinting() {
            self.foot_injury_timer += modifier as f32 * m;
        } else if self.is_running() && !self.is_sprinting() {
            self.foot_injury_timer += modifier as f32 + 2.0 * m;
        } else if !self.is_sprinting() {
            if self.foot_injury_timer > 0.0 {
                self.foot_injury_timer -= m / 3.0;
            }
            return Ok(());
        } else {
            self.foot_injury_timer += modifier as f32 + 5.0 * m;
        }
        let chance = 8500_i32.wrapping_sub(self.foot_injury_timer.floor() as i32);
        let chance = (chance as f32 * (facts.lock_fps as f32 / 30.0)) as i32;
        if rand.next(chance) <= 0 {
            self.foot_injury_timer = 0.0;
            self.body_damage
                .generate_foot_terrain_injury(rand, fast, slow, severity)?;
        }
        Ok(())
    }

    /// Completion injury of ISPickupBrokenGlass: actual worn hands item
    /// presence (even broken gloves) is the original eligibility predicate.
    pub fn apply_floor_glass_pickup_injury<R: JavaRandom, L: JavaRandom>(
        &mut self,
        gloves: bool,
        severity: i32,
        rand: &mut RandAbstract<R>,
        lua_rand: &mut RandAbstract<L>,
    ) -> Result<Option<usize>, String> {
        let fast = self.has_trait("FastHealer");
        let slow = self.has_trait("SlowHealer");
        self.body_damage
            .apply_floor_glass_pickup_injury(gloves, fast, slow, severity, rand, lua_rand)
    }

    /// zombie.characters.IsoPlayer.UpdateInputState:3978-4051, unarmed local no-combat branch, followed by updateInternal2:2356-2415.
    pub fn update_input_state(
        &mut self,
        i: LocalPlayerInput,
        r: &MovementRateInputs,
        multiplier: f32,
    ) -> Result<(), String> {
        self.update_input_state_with_foot_stage(i, r, multiplier, |_| {
            if r.foot_injury
                .is_some_and(|f| f.barefoot && (f.broken_glass || f.terrain_modifier != 0))
            {
                Err(not_ported(
                    "IsoPlayer.updateFootInjuries requires explicit RNG",
                ))
            } else {
                Ok(())
            }
        })
    }

    fn update_input_state_with_foot_stage(
        &mut self,
        i: LocalPlayerInput,
        r: &MovementRateInputs,
        multiplier: f32,
        foot_stage: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<(), String> {
        if i.attack_pressed || i.interact_pressed || self.block_movement {
            return Err(not_ported(
                "IsoPlayer.UpdateInputState combat/grapple/blocked branch",
            ));
        }
        self.running = false;
        self.sprinting = false;
        self.use_charge_time = self.charge_time;
        if !self.charging && !self.charging_lt {
            self.charge_time = 0.0;
        } else {
            self.charge_time += multiplier;
        }
        let sampled = self.sample_input_state(i)?;
        self.allow_sprint = i.allow_sprint;
        self.can_sprint_equipment = !r.equipped_no_sprint;
        self.tutorial = r.tutorial;
        self.running = i.allow_run && sampled.movement_rate > 1.95;
        self.sprinting = sampled.sprinting;
        if self.is_sprinting() && !self.just_moved {
            self.sprinting = false;
        }
        if self.is_sprinting() {
            self.running = false;
        }
        if sampled.sprinting && !self.is_sprinting() {
            self.running = true;
        }
        self.aiming = sampled.aiming;
        self.charging = sampled.charging;
        self.update_movement_rates(r)?;
        foot_stage(self)?;
        self.waiting = false;
        if self.aiming {
            self.moving = false;
            self.running = false;
            self.sprinting = false;
        }
        Ok(())
    }

    /// zombie.characters.IsoPlayer.UpdateInputState:3978-4051 itself, without its caller's movement-rate/charge processing.
    /// run_button and previous_run_button are already sampled CharacterInputComponent button getters.
    pub fn sample_input_state(&mut self, i: LocalPlayerInput) -> Result<SampledInputState, String> {
        if i.attack_pressed || i.interact_pressed {
            return Err(not_ported(
                "IsoPlayer.UpdateInputState combat/grapple branch",
            ));
        }
        let mut running = i.run_button;
        let mut aiming = i.aim_button;
        let mut charging = i.aim_button;
        if i.gamepad {
            self.input_sprinting = running && i.allow_sprint && i.sprint_button;
        } else if i.allow_sprint {
            if !i.double_tap_jog {
                self.input_sprinting = i.sprint_button;
                if self.input_sprinting {
                    self.pressed_run_timer = 1.0;
                }
            } else {
                if !i.previous_run_button
                    && i.run_button
                    && self.pressed_run_timer < 30.0
                    && self.pressed_run
                {
                    self.input_sprinting = true;
                }
                if i.previous_run_button && !i.run_button {
                    self.input_sprinting = false;
                    self.pressed_run = true;
                }
                if !running {
                    self.input_sprinting = false;
                }
                if self.pressed_run {
                    self.pressed_run_timer += 1.0;
                }
                if self.pressed_run_timer > 30.0 {
                    self.pressed_run_timer = 0.0;
                    self.pressed_run = false;
                }
            }
        } else {
            self.input_sprinting = false;
        }
        if running || self.input_sprinting {
            self.force_aim = false;
        }
        if self.force_aim {
            aiming = true;
            charging = true;
        }
        if self.force_run {
            running = true;
        }
        if self.force_sprint {
            self.input_sprinting = true;
        }
        Ok(SampledInputState {
            movement_rate: if running { 2.0 } else { 1.95 },
            sprinting: self.input_sprinting,
            aiming,
            charging,
        })
    }

    /// zombie.characters.IsoPlayer.updateMovementFromInput:2785-2857 (no path/MP debug/tutorial control theft/grapple/fall).
    pub fn movement_from_input(&mut self, i: LocalPlayerInput) -> Result<MoveVars, String> {
        if self.block_movement || self.has_path || self.auto_walk {
            return Err(not_ported(
                "IsoPlayer.updateMovementFromInput restricted branch",
            ));
        }
        let mut v = MoveVars {
            move_x: 0.0,
            move_y: 0.0,
            strafe_x: 0.0,
            strafe_y: 0.0,
            new_facing: self.base.forward_iso_direction(),
        };
        // Original updateMovementFromInput initializes zero MoveVars and
        // skips movement input when fallTime exceeds two seconds.
        if self.fall_time > 2.0 {
            return Ok(v);
        }
        let m = i.move_vector;
        self.auto_walk_direction = m;
        let a = i.aim_vector;
        self.player_move_dir.set(m.y + m.x, m.y - m.x);
        if m.x.abs() > 0.0 || m.y.abs() > 0.0 {
            self.just_moved = true;
        }
        if a.x != 0.0 || a.y != 0.0 {
            let mut a = a;
            a.normalize();
            v.new_facing = IsoDirections::from_angle_xy(a.x, a.y);
        } else if (m.x != 0.0 || m.y != 0.0) && self.player_move_dir.get_length_squared() > 0.0 {
            let mut d = self.player_move_dir;
            d.normalize();
            v.new_facing = IsoDirections::from_angle_xy(d.x, d.y);
        }
        v.move_x = self.player_move_dir.x;
        v.move_y = self.player_move_dir.y;
        if self.player_move_dir.get_length_squared() > 0.0 {
            if self.aiming {
                let mut d = Vector2::new(self.player_move_dir.x, -self.player_move_dir.y);
                d.normalize();
                let mut angle = i
                    .rendered_angle
                    .ok_or_else(|| not_ported("strafe without rendered animation angle"))?;
                let tau = std::f64::consts::TAU as f32;
                // Java compares the widened float to double Math.PI * 2, then subtracts the float tau.
                if f64::from(angle) > std::f64::consts::TAU {
                    angle -= tau;
                }
                if angle < 0.0 {
                    angle += tau;
                }
                d.rotate(angle);
                v.strafe_x = d.x;
                v.strafe_y = d.y;
                self.ip_x = self.player_move_dir.x;
                self.ip_y = self.player_move_dir.y;
            } else {
                self.base
                    .set_forward_direction(self.player_move_dir.x, self.player_move_dir.y)?;
            }
        }
        Ok(v)
    }

    /// zombie.characters.IsoPlayer.setBeenMovingSprinting:2082-2094.
    pub fn update_moving_timers(&mut self, multiplier: f32) {
        self.been_moving_for = if self.just_moved {
            self.been_moving_for + 1.25 * multiplier
        } else {
            self.been_moving_for - 0.625 * multiplier
        }
        .clamp(0.0, 70.0);
        self.been_sprinting_for = if self.just_moved && self.is_sprinting() {
            (self.been_sprinting_for + 1.25 * multiplier).clamp(0.0, 100.0)
        } else {
            0.0
        };
    }

    /// Local movement-only portion of IsoPlayer.updateInternal2. The caller runs nutrition, Lua events, endurance,
    /// timed actions and world collision in their own stages. No movement is applied to coordinates here.
    /// Unsupported active gameplay branches fail rather than substituting a guessed result.
    pub fn update_movement_input(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        multiplier: f32,
        thirty_fps_multiplier: f32,
        real_seconds: f32,
    ) -> Result<MoveVars, String> {
        self.update_movement_input_with_endurance(
            input,
            rates,
            multiplier,
            thirty_fps_multiplier,
            real_seconds,
            |_| Ok(()),
        )
    }

    /// zombie.characters.IsoPlayer.updateInternal2:2473 calls updateEndurance after input,
    /// but before assigning this tick's currentSpeed and isPlayerMoving. The legacy movement
    /// oracle intentionally uses the movement-only entry above.
    pub(crate) fn update_movement_input_with_endurance(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        multiplier: f32,
        thirty_fps_multiplier: f32,
        real_seconds: f32,
        endurance: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<MoveVars, String> {
        self.update_movement_input_with_hooks(
            input,
            rates,
            multiplier,
            thirty_fps_multiplier,
            real_seconds,
            false,
            |_, stage| {
                if stage == MovementStage::FootInjuries
                    && rates
                        .foot_injury
                        .is_some_and(|f| f.barefoot && (f.broken_glass || f.terrain_modifier != 0))
                {
                    Err(not_ported(
                        "IsoPlayer.updateFootInjuries requires explicit RNG",
                    ))
                } else {
                    Ok(())
                }
            },
            endurance,
        )
    }

    #[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
    pub(crate) fn update_movement_input_with_hooks(
        &mut self,
        input: LocalPlayerInput,
        rates: &MovementRateInputs,
        multiplier: f32,
        thirty_fps_multiplier: f32,
        real_seconds: f32,
        allow_blocked: bool,
        mut movement_stage: impl FnMut(&mut Self, MovementStage) -> Result<(), String>,
        endurance: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<MoveVars, String> {
        self.tree_trip_pending = false;
        self.in_trees_no_bush = rates.in_trees_no_bush;
        if self.is_dead()
            || self.asleep
            || self.ignore_movement
            || (self.block_movement && !allow_blocked)
            || self.has_path
            || self.in_vehicle
            || self.timed_action_active
            || self.auto_walk
            || input.attack_pressed
            || input.interact_pressed
        {
            return Err(not_ported(
                "IsoPlayer.updateInternal2 outside local free-movement branch",
            ));
        }
        if rates.foot_injury_update_required {
            return Err(not_ported(
                "IsoPlayer.updateFootInjuries (world damage/RNG)",
            ));
        }
        // d is computed from the previous frame, before running/sprinting and justMoved are reset.
        if self.closest_zombie > 1.2 {
            self.slow_timer = -1.0;
            self.slow_factor = 0.0;
        }
        self.pressed_run_button = Some(input.run_button);
        self.pressed_movement = Some(input.move_vector.get_length_squared() != 0.0);
        self.update_sneak_key(input.crouch_button);
        // IsoPlayer.updateInternal2 immediately follows updateSneakKey with
        // checkIsNearWall. Geometry has already been sampled by the scene.
        self.near_wall_crouching = self.sneaking && rates.near_wall_crouching;
        let mut delta = if self.just_moved {
            if self.is_running() || self.is_sprinting() {
                1.5f32
            } else {
                1.0
            }
        } else {
            0.0
        };
        // IsoPlayer.updateInternal2 still clears running/sprinting when
        // BlockMovement is set, but skips UpdateInputState and movement
        // rates. Its subsequent zero MoveVars still run endurance and the
        // movement/timer tail (BumpedState is not IgnoreMovement).
        if self.block_movement {
            self.running = false;
            self.sprinting = false;
            self.use_charge_time = self.charge_time;
        } else {
            self.update_input_state_with_foot_stage(input, rates, multiplier, |p| {
                movement_stage(p, MovementStage::FootInjuries)
            })?;
        }
        if self.player_move_dir.get_length_squared() == 0.0 {
            self.force_run = false;
            self.force_sprint = false;
        }
        self.movement_last_frame = self.player_move_dir;
        self.just_moved = false;
        let mut v = if self.block_movement {
            MoveVars {
                move_x: 0.0,
                move_y: 0.0,
                strafe_x: 0.0,
                strafe_y: 0.0,
                new_facing: self.base.forward_iso_direction(),
            }
        } else {
            self.movement_from_input(input)?
        };
        self.update_moving_timers(multiplier);
        if delta > 1.0 {
            let level = self.perk_level("Sprinting");
            delta *= match level {
                1 => 1.1,
                2 => 1.15,
                3 => 1.2,
                4 => 1.25,
                5 => 1.3,
                6 => 1.35,
                7 => 1.4,
                8 => 1.45,
                9 => 1.5,
                10 => 1.6,
                _ => 0.9,
            };
        }
        if delta > 1.0 && self.has_trait("athletic") {
            delta *= 1.2;
        }
        if delta > 1.0 {
            if self.has_trait("overweight") {
                delta *= 0.99;
            }
            if self.has_trait("obese") {
                delta *= 0.85;
            }
            if self.nutrition.weight > 120.0 {
                delta *= 0.97;
            }
            if self.has_trait("Out of Shape") {
                delta *= 0.99;
            }
            if self.has_trait("unfit") {
                delta *= 0.8;
            }
        }
        endurance(self)?;
        if self.aiming && self.just_moved {
            delta *= 0.7;
        }
        if self.aiming {
            delta *= match self.perk_level("Nimble") {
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
        }
        self.walking = delta > 0.0;
        if self.aiming {
            if input.aim_vector.get_length_squared() > 0.0 {
                self.base
                    .set_forward_direction(input.aim_vector.x, input.aim_vector.y)?;
            }
            v.new_facing = self.base.forward_iso_direction();
        }
        if self.last_angle != self.base.forward_direction {
            self.last_angle = self.base.forward_direction;
            self.dirty_recalc_grid_stack_time = 2.0;
        }
        if !input.animation_ready && self.fall_time == 0.0 && !self.aiming {
            self.base.set_forward_iso_direction(v.new_facing)?;
        }
        if self.aiming && !input.gamepad {
            self.player_move_dir.set(v.move_x, v.move_y);
        }
        if !self.aiming && self.just_moved {
            self.player_move_dir = self.base.forward_direction;
        }
        self.current_speed = if !self.just_moved {
            0.0
        } else if self.is_sprinting() {
            1.5
        } else if self.is_running() {
            1.0
        } else {
            0.5
        };
        if self.slow_timer > 0.0 {
            self.slow_timer -= real_seconds;
            self.current_speed *= 1.0 - self.slow_factor;
            self.slow_factor = (self.slow_factor - multiplier / 100.0).max(0.0);
        } else {
            self.slow_factor = 0.0;
        }
        self.player_move_dir.set_length(self.current_speed);
        if self.player_move_dir.get_length_squared() != 0.0 {
            self.dirty_recalc_grid_stack_time = 10.0;
        }
        self.closest_zombie = 1000000.0;
        self.base.moving.weight = 0.3;
        // IsoPlayer.updateInternal2: separate() runs here, before
        // isPlayerMoving, inTrees/sprint downgrade, and the base stats stage.
        movement_stage(self, MovementStage::Separate)?;
        self.player_moving = self.just_moved;
        // IsoPlayer.calculateInTreesSpeed: profession and current running
        // state, before the sprint downgrade. The original variable persists
        // after leaving a tree square.
        if rates.in_trees {
            let profession = self
                .base
                .descriptor
                .as_ref()
                .and_then(|d| ResourceLocation::of(&d.profession).ok());
            let is_profession = |name: &str| {
                profession
                    .as_ref()
                    .is_some_and(|p| p.namespace == "base" && p.path == name)
            };
            let mut speed = if is_profession("parkranger") {
                1.3
            } else {
                1.0
            };
            if is_profession("lumberjack") {
                speed = 1.15;
            }
            if self.is_running() {
                speed *= 1.1;
            }
            self.walk_speed_trees = Some(speed);
        }
        if self.is_sprinting()
            && (rates.sprint_obstacle
                || rates.in_trees
                || self.walk_speed < 0.4
                || self.walk_injury > 0.5)
        {
            if rates.run_speed_modifier < 1.0 {
                self.moodle_cant_sprint = true;
            }
            self.sprinting = false;
            self.running = true;
            if rates.sprint_obstacle || rates.in_trees_no_bush {
                self.force_sprint = false;
                self.tree_trip_pending = true;
            }
        }
        self.delta_x = v.strafe_x;
        self.delta_y = v.strafe_y;
        self.wind_speed = rates.wind_speed;
        self.wind_force = rates.wind_force;
        // The multiplier is also consumed by the separate falling/stats/state-machine stages, not here.
        let _ = thirty_fps_multiplier;
        Ok(v)
    }
}

/// Source-backed animation callbacks exposed as snapshots. Missing callbacks are not invented; the caller
/// must reject states that need unported variables/AI-state effects until those are implemented.
impl IAnimationVariableSource for LocalPlayer {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        let (value, read_only) = match key.trim().to_ascii_lowercase().as_str() {
            "ismoving" => (SlotValue::Bool(self.player_moving), true),
            "bmoving" => (SlotValue::Bool(self.moving), false),
            "bdead" => (SlotValue::Bool(self.is_dead()), true),
            "bfalling" => (SlotValue::Bool(self.is_falling()), true),
            "fallspeedseverity" => (
                SlotValue::String(Some(format!(
                    "{:?}",
                    super::player_landing::FallDamage::from_speed(self.last_fall_speed).severity
                ))),
                true,
            ),
            "falltime" => (SlotValue::Float(self.fall_time), true),
            "hastimedactions" => (SlotValue::Bool(self.timed_action_active), true),
            "pressedmovement" => (SlotValue::Bool(self.pressed_movement?), false),
            "pressedrunbutton" => (SlotValue::Bool(self.pressed_run_button?), false),
            "beenmovingfor" => (SlotValue::Float(self.been_moving_for), true),
            "isrunning" | "run" => (SlotValue::Bool(self.is_running()), false),
            "issprinting" | "sprint" => (SlotValue::Bool(self.is_sprinting()), false),
            "aim" => (SlotValue::Bool(self.aiming), true),
            "isstrafing" => (SlotValue::Bool(self.aiming), true),
            // Horizontal unarmed aim without a ballistic controller or
            // combat target: the original target/current pitch and floor
            // aim amount stay at their initialized zero values.
            "verticalaimangle" | "aimatflooramount" => (SlotValue::Float(0.0), true),
            "sneaking" => (SlotValue::Bool(self.sneaking), false),
            "nearwallcrouching" => (SlotValue::Bool(self.near_wall_crouching), false),
            "blockmovement" => (SlotValue::Bool(self.block_movement), false),
            "walkspeed" => (SlotValue::Float(self.walk_speed), false),
            "intrees" => (SlotValue::Bool(self.in_trees_no_bush), true),
            "walkspeedtrees" => (SlotValue::Float(self.walk_speed_trees?), false),
            "runspeed" => (SlotValue::Float(self.run_speed), true),
            "walkinjury" => (SlotValue::Float(self.walk_injury), true),
            "idlespeed" => (SlotValue::Float(self.idle_speed), false),
            "strafespeed" if self.strafe_speed_set => (SlotValue::Float(self.strafe_speed), false),
            "sneaklimpspeedscale" => (SlotValue::Float(self.sneak_limp_speed_scale), false),
            "deltax" => (SlotValue::Float(self.delta_x), false),
            "deltay" => (SlotValue::Float(self.delta_y), false),
            "ipx" => (SlotValue::Float(self.ip_x), false),
            "ipy" => (SlotValue::Float(self.ip_y), false),
            "windspeed" => (SlotValue::Float(self.wind_speed), false),
            "windforce" => (SlotValue::Float(self.wind_force), false),
            "beensprintingfor" => (SlotValue::Float(self.been_sprinting_for), true),
            _ => return None,
        };
        Some(AnimationVariableSlot {
            key: key.to_string(),
            value,
            read_only,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::Random;

    fn spawn(rand: &mut RandAbstract<Random>, descriptor: Option<SurvivorDesc>) -> LocalPlayer {
        LocalPlayer::new(
            rand,
            LocalPlayerSpawn {
                x: 10,
                y: 20,
                z: 1,
                descriptor,
                last_stand: false,
            },
            &mut 42,
            |r| BareHandsIdentity::create_plain(r, 7, None),
            |_, _| Ok(HumanVisual::default()),
            |_, _| Ok(()),
        )
        .unwrap()
    }

    #[test]
    fn crouch_key_toggles_only_on_press_and_wall_state_follows_sneaking() {
        let mut p = spawn(
            &mut RandAbstract::new(Random::new(42)),
            Some(SurvivorDesc::default()),
        );
        let rates = MovementRateInputs {
            near_wall_crouching: true,
            ..Default::default()
        };
        for (down, expected) in [
            (false, false),
            (true, true),
            (true, true),
            (false, true),
            (true, false),
            (true, false),
            (false, false),
        ] {
            p.update_movement_input(
                LocalPlayerInput {
                    crouch_button: down,
                    ..Default::default()
                },
                &rates,
                1.6,
                1.0,
                1.0 / 30.0,
            )
            .unwrap();
            assert_eq!(p.sneaking, expected);
            assert_eq!(p.near_wall_crouching, expected);
        }
        assert!(p.update_sneak_key(true));
        assert!(p.sneaking);
        assert!(!p.update_sneak_key(true));
        assert!(!p.update_sneak_key(false));
        assert!(p.sneaking);
    }

    #[test]
    fn supplied_descriptor_constructor_preserves_rng_order_and_position() {
        let mut rand = RandAbstract::new(Random::new(1234));
        let mut expected = RandAbstract::new(Random::new(1234));
        let patience = expected.next_range(20, 150);
        let _outfit_seed = expected.next(i32::MAX);
        let bare_hands_id = expected.next(2146250223) + 1233423;
        let colour = [
            expected.next(135) + 120,
            expected.next(135) + 120,
            expected.next(135) + 120,
            255,
        ];
        let p = spawn(&mut rand, Some(SurvivorDesc::default()));
        assert_eq!(p.base.patience, patience);
        assert_eq!(p.bare_hands.id, bare_hands_id);
        assert_eq!(p.speak_colour, colour);
        assert_eq!(rand.id(), expected.id());
        assert_eq!(
            (p.base.moving.x, p.base.moving.y, p.base.moving.z),
            (10.5, 20.5, 1.0)
        );
        assert_eq!(
            (p.next_x, p.next_y, p.last_x, p.last_y),
            (10.0, 20.0, 10.0, 20.0)
        );
        assert_eq!(p.base.forward_iso_direction(), IsoDirections::W);
        assert!(!p.is_dead());
        assert_eq!(p.inventory.containers()[p.inventory.root].capacity, 50);
        assert!(p.inventory.containers()[p.inventory.root].explored);
    }

    #[test]
    fn null_descriptor_draws_six_stats_between_weapon_and_colour() {
        let mut rand = RandAbstract::new(Random::new(9));
        let p = spawn(&mut rand, None);
        assert_eq!(rand.id(), 12);
        assert_eq!(p.base.descriptor.as_ref().unwrap().id, 42);
    }

    #[test]
    fn neutral_creation_initializes_physical_perks_and_capacity() {
        let mut rng = RandAbstract::new(Random::new(42));
        let mut p = spawn(&mut rng, Some(SurvivorDesc::default()));
        let draws = rng.id();
        assert_eq!(p.perk_level("Strength"), 0);
        p.initialize_neutral_perks().unwrap();
        for name in ["Fitness", "Strength"] {
            assert_eq!(p.perk_level(name), 5);
            assert_eq!(p.xp.xp_map[name], 37500.0);
            assert!(p
                .base
                .descriptor
                .as_ref()
                .unwrap()
                .xp_boosts
                .contains(&(name.into(), 3)));
        }
        assert_eq!(p.max_weight, 12);
        assert_eq!(rng.id(), draws);
        assert!(p.initialize_neutral_perks().is_err());
        assert_eq!(p.xp.perk_list.len(), 2);
    }

    #[test]
    fn combat_xp_uses_original_boosts_thresholds_and_nutrition() {
        let mut p = spawn(
            &mut RandAbstract::new(Random::new(42)),
            Some(SurvivorDesc::default()),
        );
        p.initialize_neutral_perks().unwrap();
        let sandbox = crate::zombie::sandbox_options::SandboxOptions::new();
        p.award_combat_xp("SmallBlunt", 3.0, &sandbox).unwrap();
        assert_eq!(p.xp.xp_map["SmallBlunt"], 0.75);
        p.award_combat_xp("SmallBlunt", 297.0, &sandbox).unwrap();
        assert_eq!(p.perk_level("SmallBlunt"), 1);
        assert_eq!(p.xp.xp_map["SmallBlunt"], 75.0);
        p.nutrition.proteins = 100.0;
        p.award_combat_xp("Strength", 2.0, &sandbox).unwrap();
        assert_eq!(p.xp.xp_map["Strength"], 37503.0);
        p.asleep = true;
        p.award_combat_xp("SmallBlunt", 3.0, &sandbox).unwrap();
        assert_eq!(p.xp.xp_map["SmallBlunt"], 75.0);
    }

    #[test]
    fn keyboard_priority_and_input_do_not_move_world_coordinates() {
        let mut rand = RandAbstract::new(Random::new(1));
        let mut p = spawn(&mut rand, Some(SurvivorDesc::default()));
        let input = LocalPlayerInput {
            move_vector: LocalPlayerInput::keyboard_move_vector(
                true, true, true, true, false, true,
            ),
            animation_ready: true,
            ..Default::default()
        };
        let rates = MovementRateInputs::default();
        let v = p
            .update_movement_input(input, &rates, 0.8, 1.0, 1.0 / 60.0)
            .unwrap();
        assert_eq!(v.new_facing, IsoDirections::W);
        assert_eq!(p.player_move_dir, Vector2::new(-0.5, 0.0));
        assert_eq!(p.current_speed, 0.5);
        assert!(p.just_moved && p.player_moving);
        assert!(!p.walking); // d uses the preceding frame, not current input
        assert_eq!((p.base.moving.x, p.base.moving.y), (10.5, 20.5));
        assert_eq!(p.been_moving_for, 1.0);
        p.update_movement_input(input, &rates, 0.8, 1.0, 1.0 / 60.0)
            .unwrap();
        assert!(p.walking);
    }

    #[test]
    fn sprinter_attack_slow_is_consumed_by_player_movement() {
        use crate::zombie::ai::states::attack_state::apply_sprinter_attack_slow;
        let mut rand = RandAbstract::new(Random::new(1));
        let mut p = spawn(&mut rand, Some(SurvivorDesc::default()));
        let input = LocalPlayerInput {
            move_vector: LocalPlayerInput::keyboard_move_vector(
                true, false, false, false, false, true,
            ),
            animation_ready: true,
            ..Default::default()
        };
        // Two sprinter attacks in one world tick, before the player's movement.
        apply_sprinter_attack_slow(&mut p.slow_factor, &mut p.slow_timer, 1.6);
        apply_sprinter_attack_slow(&mut p.slow_factor, &mut p.slow_timer, 1.6);
        let rates = MovementRateInputs::default();
        // IsoPlayer.TestZombieSpotPlayer observed an upright attacker within
        // 1.2 Manhattan tiles before this updateInternal2 invocation.
        p.closest_zombie = 0.8;
        // The same GameTime multiplier feeds AttackState and the player's
        // currentSpeed/slowFactor update; these cannot represent two clocks.
        p.update_movement_input(input, &rates, 1.6, 1.6, 1.0 / 30.0)
            .unwrap();
        assert!((p.current_speed - 0.47).abs() < 1e-6);
        assert!((p.player_move_dir.get_length() - 0.47).abs() < 1e-6);
        assert!((p.slow_factor - 0.044).abs() < 1e-6);
        assert!((p.slow_timer - (33.2 - 1.0 / 30.0)).abs() < 1e-5);
        // updateInternal2 resets the nearest-distance field every frame;
        // the next visibility pass must populate it again.
        p.closest_zombie = 0.8;
        p.update_movement_input(input, &rates, 1.6, 1.6, 1.0 / 30.0)
            .unwrap();
        assert!((p.current_speed - 0.478).abs() < 1e-6);
        assert!((p.slow_factor - 0.028).abs() < 1e-6);
    }

    #[test]
    fn sprint_requires_previous_movement_then_falls_back_at_endurance_level_two() {
        let mut rand = RandAbstract::new(Random::new(2));
        let mut p = spawn(&mut rand, Some(SurvivorDesc::default()));
        let i = LocalPlayerInput {
            move_vector: Vector2::new(0.0, -2.0),
            run_button: true,
            sprint_button: true,
            animation_ready: true,
            ..Default::default()
        };
        let rates = MovementRateInputs::default();
        p.update_movement_input(i, &rates, 0.8, 1.0, 0.016).unwrap();
        assert!(p.is_running() && !p.is_sprinting());
        assert_eq!(p.current_speed, 1.0);
        p.update_movement_input(i, &rates, 0.8, 1.0, 0.016).unwrap();
        assert!(p.is_sprinting());
        assert_eq!(p.current_speed, 1.5);
        p.moodles.moodles[MoodleType::Endurance as usize].level = 2;
        p.update_movement_input(i, &rates, 0.8, 1.0, 0.016).unwrap();
        assert!(p.is_running() && !p.is_sprinting());
        assert_eq!(p.current_speed, 1.0);
    }

    #[test]
    fn unsupported_attack_and_foot_damage_are_explicit() {
        let mut rand = RandAbstract::new(Random::new(3));
        let mut p = spawn(&mut rand, Some(SurvivorDesc::default()));
        let i = LocalPlayerInput {
            attack_pressed: true,
            ..Default::default()
        };
        assert!(p
            .update_movement_input(i, &MovementRateInputs::default(), 1.0, 1.0, 0.016)
            .is_err());
        let r = MovementRateInputs {
            foot_injury_update_required: true,
            ..Default::default()
        };
        assert!(p.update_movement_rates(&r).is_err());
    }

    #[test]
    fn injury_rates_use_java_groin_first_alternating_side_order() {
        let mut body = BodyDamage::new(true);
        body.body_parts[6].scratch_time = 3.0;
        body.body_parts[6].bandaged = true;
        body.body_parts[11].additional_pain = 30.0;
        body.body_parts[15].have_bullet = true;
        let r = MovementRateInputs::default().with_body(&body).unwrap();
        assert_eq!(r.torso_injuries[0], (true, true));
        assert_eq!(r.upper_leg_additional_pain, 30.0);
        // Foot_L is on the right accumulator because Groin is the first (left) iteration.
        assert_eq!(r.foot_injury_speed, 1.0);
        body.body_parts[15].have_bullet = false;
        body.body_parts[16].have_bullet = true;
        let r = MovementRateInputs::default().with_body(&body).unwrap();
        assert_eq!(r.foot_injury_speed, -1.0);
    }

    #[test]
    fn deferred_root_comes_from_animation_and_does_not_change_world_position() {
        let mut rand = RandAbstract::new(Random::new(4));
        let mut p = spawn(&mut rand, Some(SurvivorDesc::default()));
        let mut anim = AnimationPlayer::default();
        let delta = Vector2::new(0.03125, -0.0625);
        anim.deferred_movement = delta;
        anim.deferred_movement_accum = delta;
        p.preupdate();
        assert_eq!(p.try_consume_deferred_movement(&mut anim).unwrap(), delta);
        assert_eq!(anim.deferred_movement_accum, Vector2::default());
        assert_eq!((p.base.moving.x, p.base.moving.y), (10.5, 20.5));
        p.has_path = true;
        assert!(p.try_consume_deferred_movement(&mut anim).is_err());
    }
}
