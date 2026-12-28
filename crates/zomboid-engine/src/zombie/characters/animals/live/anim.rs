//! The animation of a live animal: IsoGameCharacter.postUpdateAnimating over the action groups and animation sets of
//! its kind (`media/actiongroups/<animset>`, `media/AnimSets/<animset>`). It moves the animal (the deferred movement)
//! and chooses its state.
//!
//! Two differences of order from the original: the animator draws from a generator of its own (it takes a
//! `java.util.Random` one here), and a state's `animEvent` runs when the animator's step ends, not inside it.
use std::rc::Rc;

use super::ground::{Cx, Effect, Key};
use super::states::AnimalState;
use super::{LiveAnimal, LiveAnimals};
use crate::java::{self, Random};
use crate::zombie::characters::action::action_context::ActionContext;
use crate::zombie::characters::action::action_group::ActionGroup;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::advanced_animator::{
    AdvancedAnimator, AnimatorOwner, Env,
};
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::{AnimEvent, AnimEventKind};
use crate::zombie::core::skinnedmodel::advancedanimation::animation_set::AnimationSet;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_reference::AnimationVariableReference;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::AnimationVariableSlot;
use crate::zombie::core::skinnedmodel::advancedanimation::i_animation_variable_source::IAnimationVariableSource;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::core::skinnedmodel::animation::animation_player::{
    vector2_get_direction, AnimationPlayer,
};
use crate::zombie::core::skinnedmodel::animation::animation_track::AnimationTrack;

/// What an animal's kind loads once from the player's files: its action group, its animation set and the clips of its
/// skeleton
#[derive(Clone)]
pub struct AnimalAnimAssets {
    pub action_group: Rc<ActionGroup>,
    pub anim_set: Rc<AnimationSet>,
    pub clips: Rc<AnimationClips>,
    /// `AdvancedAnimator.motionScale` and `rotationScale` (`media/AnimSets/Defaults.xml`)
    pub motion_scale: f32,
    pub rotation_scale: f32,
}

/// The `StateMachineComponent` pieces of one animal, and the turning flags of IsoGameCharacter
pub struct AnimalAnim {
    pub context: ActionContext,
    pub animator: AdvancedAnimator,
    pub player: AnimationPlayer,
    clips: Rc<AnimationClips>,
    rand: RandAbstract<Random>,
    pub is_turning: bool,
    is_turning_around: bool,
    is_turning90: bool,
    initial_turning_around_target: f32,
    /// `getMaxTwist()`
    max_twist: f32,
    /// The bones are posed for drawing too
    pub visual: bool,
}

/// An anim event a state still has to answer
struct Reported {
    name: String,
    parameter: Option<String>,
}

/// The animal as the animator's character
struct Owner<'a> {
    animal: &'a mut LiveAnimal,
    context: &'a mut ActionContext,
    max_twist: &'a mut f32,
    reported: &'a mut Vec<Reported>,
    sounds: &'a mut Vec<String>,
}

impl IAnimationVariableSource for Owner<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        (self.context.get_variable(key)).or_else(|| self.animal.variable(key))
    }
}

/// The animal's variables while its action context is updated
struct View<'a>(&'a LiveAnimal);

impl IAnimationVariableSource for View<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.0.variable(key)
    }
}

/// Boolean.parseBoolean
fn parse_boolean(value: Option<&str>) -> bool {
    value.is_some_and(|v| java::equals_ignore_case(v, "true"))
}

impl AnimatorOwner for Owner<'_> {
    fn is_player_ready(&self) -> bool {
        true
    }

    /// zombie.characters.IsoGameCharacter.OnAnimEvent: the handler of the event's name, `ActionContext.reportEvent`,
    /// then the state's `animEvent`, kept for later
    fn on_anim_event(
        &mut self,
        layer_depth: i32,
        layer_state_name: Option<&str>,
        _track: Option<&AnimationTrack>,
        event: &AnimEvent,
        _rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let name = event.event_name.as_deref().unwrap_or_default();
        if java::trim(name).is_empty() {
            return Ok(());
        }
        let parameter = event.parameter_value.as_deref();
        match (&event.kind, java::to_lower_case(name).as_str()) {
            (
                AnimEventKind::SetVariable {
                    variable_reference,
                    set_variable_value,
                },
                "setvariable",
            ) => {
                // setVariable(String, String)
                (self.animal).set_str(&variable_reference.name, set_variable_value);
            }
            (_, "clearvariable") => {
                if let Some(p) = parameter {
                    let r = AnimationVariableReference::from_raw_variable_name(p);
                    self.animal.vars.clear(&r.name);
                }
            }
            (_, "playsound") | (_, "playsoundnoblend") => {
                self.sounds.extend(parameter.map(str::to_string))
            }
            (_, "setonfloor") => self.animal.on_floor = parse_boolean(parameter),
            (_, "isalmostup") => self.animal.on_floor = false,
            // Footstep: IsoAnimal's steps are breed sounds (`PlayBreedSound`); the others are for a person or a zombie
            _ => {}
        }
        self.context.report_event_for_state(layer_state_name, name);
        if layer_depth <= 0 {
            self.reported.push(Reported {
                name: name.to_string(),
                parameter: parameter.map(str::to_string),
            });
        }
        Ok(())
    }

    fn set_variable_bool(
        &mut self,
        reference: &AnimationVariableReference,
        value: bool,
    ) -> Result<(), String> {
        self.animal.set_bool(&reference.name, value);
        Ok(())
    }

    fn set_variable_float(&mut self, key: &str, value: f32) -> Result<(), String> {
        if java::equals_ignore_case(key, "maxTwist") {
            *self.max_twist = value;
        } else {
            self.animal.set_float(key, value);
        }
        Ok(())
    }
}

impl AnimalAnim {
    /// `getActionContext().setGroup(ActionGroup.getActionGroup(adef.animset))`, `getAdvancedAnimator().setAnimSet(...)`
    /// and onAnimPlayerCreated
    pub fn new(assets: &AnimalAnimAssets, seed: i64) -> Self {
        let mut context = ActionContext::new();
        context.set_group(assets.action_group.clone());
        let mut animator =
            AdvancedAnimator::init(Some(assets.anim_set.clone()), assets.clips.clone());
        animator.motion_scale = assets.motion_scale;
        animator.rotation_scale = assets.rotation_scale;
        let mut player = AnimationPlayer::default();
        player.set_twist_bones(&["Bip01_Head"]);
        player.set_counter_rotation_bone("Bip01");
        AnimalAnim {
            context,
            animator,
            player,
            clips: assets.clips.clone(),
            rand: RandAbstract::new(Random::new(seed)),
            is_turning: false,
            is_turning_around: false,
            is_turning90: false,
            initial_turning_around_target: 0.0,
            max_twist: 15.0,
            visual: false,
        }
    }

    pub fn clips(&self) -> &AnimationClips {
        &self.clips
    }

    pub fn shared_clips(&self) -> Rc<AnimationClips> {
        self.clips.clone()
    }

    fn target_twist(&self) -> f32 {
        pz_math::rad_to_deg(self.player.target_twist_angle)
    }

    /// zombie.characters.IsoGameCharacter.shouldBeTurning; an animal never aims or attacks as a person
    fn should_be_turning(&self, state_moving: bool) -> bool {
        let twisting = self.target_twist().abs() > 1.0;
        if state_moving {
            return twisting;
        }
        pz_math::rad_to_deg(self.player.excess_twist).abs() > 1.0 || self.is_turning && twisting
    }

    /// The turning flags of postUpdateAnimating: true for the event `Turn180Started`, `Turn180TargetChanged` second
    fn update_turning(&mut self, state_moving: bool, direction: f32) -> (bool, bool) {
        self.is_turning = self.should_be_turning(state_moving);
        let twist = self.target_twist().abs();
        // shouldBeTurning90
        self.is_turning90 = self.is_turning && (self.is_turning90 || twist > 65.0);
        // shouldBeTurningAround, setTurningAround
        let limit = if self.is_turning_around { 45.0 } else { 110.0 };
        let around = self.is_turning && twist > limit;
        let was = std::mem::replace(&mut self.is_turning_around, around);
        if around && !was {
            self.initial_turning_around_target = direction;
            return (true, false);
        }
        if around && was {
            let moved = pz_math::get_closest_angle(
                pz_math::deg_to_rad(self.initial_turning_around_target),
                pz_math::deg_to_rad(direction),
            );
            if pz_math::rad_to_deg(moved).abs() > 90.0 {
                self.is_turning_around = false;
                return (false, true);
            }
        }
        (false, false)
    }
}

impl LiveAnimals {
    /// `shouldBeTurning()`; without an animation it turns at once
    pub fn should_be_turning(&self, id: Key) -> bool {
        let moving = self.is_state_moving(id);
        let anim = self.a(id).anim.as_ref();
        anim.is_some_and(|a| a.should_be_turning(moving))
    }

    /// AnimationPlayer.updateForwardDirection(character)
    pub fn refresh_forward(&mut self, id: Key) {
        let a = self.m(id);
        if let Some(anim) = a.anim.as_mut() {
            anim.player.update_forward_direction(a.forward, false, 0.75);
        }
    }

    /// The state the action context is in: StateMachineComponent.actionStateChanged
    fn action_state_changed(
        &mut self,
        id: Key,
        anim: &mut AnimalAnim,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let root = anim.context.get_current_state_name();
        let children = anim.context.get_child_state_names();
        anim.animator.set_state_names(&root, &children)?;
        if let Some(state) = AnimalState::of_action_state(&root) {
            self.change_state(id, state, cx);
        }
        Ok(())
    }

    /// zombie.characters.IsoGameCharacter.postUpdateAnimating, for an animal of the world or on a hook
    pub fn update_animation(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let Some(mut anim) = self.get_mut(id).and_then(|a| a.anim.take()) else {
            return Ok(());
        };
        let r = self.animate(id, &mut anim, cx);
        // a state's change may have deleted the animal
        if let Some(a) = self.get_mut(id) {
            a.anim = Some(anim);
        }
        let reported = r?;
        for e in reported {
            if self.get(id).is_none_or(|a| a.deleted) {
                break;
            }
            self.state_anim_event(id, &e.name, e.parameter.as_deref(), cx)?;
        }
        Ok(())
    }

    fn animate(
        &mut self,
        id: Key,
        anim: &mut AnimalAnim,
        cx: &mut Cx,
    ) -> Result<Vec<Reported>, String> {
        let mut reported = Vec::new();
        let mut sounds = Vec::new();
        let moving = self.is_state_moving(id);
        let forward = self.a(id).forward;
        anim.player.update_forward_direction(forward, false, 0.75);
        let direction = pz_math::rad_to_deg(vector2_get_direction(forward.x, forward.y));
        let (started, changed) = anim.update_turning(moving, direction);
        if started {
            anim.context.report_event("Turn180Started");
        }
        if changed {
            anim.context.report_event("Turn180TargetChanged");
        }
        self.m(id).set_bool("isTurning", anim.is_turning);
        self.m(id)
            .set_bool("isTurningAround", anim.is_turning_around);
        self.m(id).set_bool("isTurning90", anim.is_turning90);
        if anim.context.update(&View(self.a(id))) {
            self.action_state_changed(id, anim, cx)?;
        }
        // GameTime.getTimeDelta
        let dt = cx.mult() / 0.8 / 1.0 / 60.0;
        let in_world = self.a(id).current.is_some();
        let forward = self.a(id).forward;
        let turn_delta = self.a(id).turn_delta;
        let AnimalAnim {
            context,
            animator,
            player,
            rand,
            max_twist,
            ..
        } = anim;
        let animal = self.m(id);
        let mut owner = Owner {
            animal,
            context,
            max_twist,
            reported: &mut reported,
            sounds: &mut sounds,
        };
        if in_world {
            let mut env = Env {
                owner: &mut owner,
                rand,
            };
            animator.update(dt, &mut env)?;
        }
        for e in [
            "ActiveAnimFinished",
            "ActiveAnimFinishing",
            "ActiveAnimLooped",
        ] {
            owner.context.clear_event(e);
        }
        // applyDeltas; `moveDelta` is 1
        let turn_multiplier = f32::max(1.0 - 1.0 / 2.0, 0.0);
        player.angle_step_delta = turn_multiplier * if anim.is_turning { turn_delta } else { 0.0 };
        player.angle_twist_delta = turn_multiplier * turn_delta * 1.8;
        player.max_twist_angle = pz_math::deg_to_rad(*owner.max_twist);
        player.update_forward_direction(forward, false, 0.75);
        {
            let mut env = Env {
                owner: &mut owner,
                rand,
            };
            animator.update_animation_player(dt, &mut env)?;
        }
        player.do_angles(dt);
        let skin = anim.clips.skinning_data().filter(|_| anim.visual);
        if let Some(skin) = skin {
            let normalize = player.standard_pose_needs_first_frame(skin);
            animator.calculate_deferred_movement_with_normalization(player, normalize)?;
            player.update_standard_pose_from_clips(&anim.clips, animator.tracks(), true)?;
        } else {
            animator.calculate_deferred_movement(player)?;
        }
        for name in sounds {
            self.effects.push(Effect::Sound { animal: id, name });
        }
        Ok(reported)
    }
}
