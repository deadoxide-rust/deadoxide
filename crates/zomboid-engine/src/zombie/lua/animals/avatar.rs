//! The part of zombie.core.skinnedmodel.advancedanimation.AnimatedModel that shows an animal in a window
//! (UI3DModel): its looks as setCharacter copied them, an animator of its own over the animal's animation set, and the
//! model's variables.
//!
//! NOT PORTED: the variables and events of a person's model (its idle clip is the only one drawn).
use std::rc::Rc;

use super::draw::{look_of_live, mesh_of, AnimalDraw};
use super::{host, on_animal};
use crate::java::Random;
use crate::zombie::characters::action::action_context::ActionContext;
use crate::zombie::characters::animals::live::anim::AnimalAnimAssets;
use crate::zombie::characters::animals::live::ground::Key;
use crate::zombie::characters::animals::live::Variables;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::advancedanimation::advanced_animator::{
    AdvancedAnimator, AnimatorOwner, Env,
};
use crate::zombie::core::skinnedmodel::advancedanimation::anim_event::AnimEvent;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_reference::AnimationVariableReference;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::{
    AnimationVariableSlot, SlotValue,
};
use crate::zombie::core::skinnedmodel::advancedanimation::i_animation_variable_source::IAnimationVariableSource;
use crate::zombie::core::skinnedmodel::animation::animation_player::AnimationPlayer;
use crate::zombie::core::skinnedmodel::animation::animation_track::AnimationTrack;
use crate::zombie::core::skinnedmodel::animation::pose::SkeletonPose;
use crate::zombie::lua::exposer::{Fail, JavaStatics};

/// An animal's model in the UI: two are equal when they are the same moment of the same model
#[derive(Clone)]
pub struct AvatarDraw(pub Rc<AnimalDraw>);

impl PartialEq for AvatarDraw {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AvatarDraw {}

impl std::hash::Hash for AvatarDraw {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

impl std::fmt::Debug for AvatarDraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} with {}", self.0.mesh, self.0.texture)
    }
}

/// `animSetName`, the variables (AnimatedModel is their AnimationVariableSource) and the animal of a UI3DModel
#[derive(Default)]
pub struct AvatarModel {
    /// None: "player-avatar"
    pub anim_set: Option<String>,
    pub vars: Variables,
    /// `character`, when it is an animal
    pub character: Option<Key>,
    animal: Option<Animated>,
}

struct Animated {
    mesh: String,
    texture: String,
    scale: f32,
    assets: AnimalAnimAssets,
    context: ActionContext,
    animator: AdvancedAnimator,
    player: AnimationPlayer,
    rand: RandAbstract<Random>,
    last: Option<AvatarDraw>,
}

struct Owner<'a> {
    context: &'a mut ActionContext,
    vars: &'a mut Variables,
}

struct View<'a>(&'a Variables);

impl IAnimationVariableSource for View<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.0.slot(key)
    }
}

impl IAnimationVariableSource for Owner<'_> {
    fn get_variable(&self, key: &str) -> Option<AnimationVariableSlot> {
        self.vars.slot(key)
    }
}

impl AnimatorOwner for Owner<'_> {
    fn is_player_ready(&self) -> bool {
        true
    }

    /// AnimatedModel.OnAnimEvent
    fn on_anim_event(
        &mut self,
        _layer_depth: i32,
        layer_state_name: Option<&str>,
        _track: Option<&AnimationTrack>,
        event: &AnimEvent,
        _rand: &mut RandAbstract<Random>,
    ) -> Result<(), String> {
        let name = event.event_name.as_deref().unwrap_or_default();
        if !crate::java::trim(name).is_empty() {
            self.context.report_event_for_state(layer_state_name, name);
        }
        Ok(())
    }

    fn set_variable_bool(
        &mut self,
        reference: &AnimationVariableReference,
        value: bool,
    ) -> Result<(), String> {
        self.vars.set(&reference.name, SlotValue::Bool(value));
        Ok(())
    }

    fn set_variable_float(&mut self, key: &str, value: f32) -> Result<(), String> {
        self.vars.set(key, SlotValue::Float(value));
        Ok(())
    }
}

/// `GameTime.fpsMultiplier = 100` around an update that has to finish its blends: GameTime.getTimeDelta
const LONG: f32 = 100.0 / 60.0;

impl AvatarModel {
    /// AnimatedModel.setCharacter and setModelData of an animal; `state` is UI3DModel's
    pub fn set_animal(
        &mut self,
        s: &Rc<JavaStatics>,
        key: Key,
        state: Option<&str>,
    ) -> Result<(), Fail> {
        self.character = Some(key);
        self.animal = None;
        let (look, scale, kind_model) = on_animal(s, key, |a| {
            let model = a.animal.adef.body_model_str.clone();
            (look_of_live(&a.animal), a.animal.data.size, model)
        })?;
        let set = self.anim_set.as_deref().unwrap_or("player-avatar");
        let assets = host::assets_of(s, set, kind_model.as_deref())?;
        let found = look.and_then(|(model, texture)| Some((mesh_of(s, &model)?, texture)));
        let (Some(assets), Some((mesh, texture))) = (assets, found) else {
            return Ok(());
        };
        let mut context = ActionContext::new();
        context.set_group(assets.action_group.clone());
        let mut animator =
            AdvancedAnimator::init(Some(assets.anim_set.clone()), assets.clips.clone());
        animator.motion_scale = assets.motion_scale;
        animator.rotation_scale = assets.rotation_scale;
        let mut a = Animated {
            mesh,
            texture,
            scale,
            assets,
            context,
            animator,
            player: AnimationPlayer::default(),
            rand: RandAbstract::new(Random::new(i64::from(key))),
            last: None,
        };
        let root = match state.filter(|n| !crate::java::trim(n).is_empty()) {
            Some(state) => state.to_string(),
            None => a.context.get_current_state_name(),
        };
        let children = a.context.get_child_state_names();
        let started = (a.animator.set_state_names(&root, &children))
            .and_then(|()| a.update(&mut self.vars, LONG));
        match started {
            Ok(()) => self.animal = Some(a),
            Err(e) => self.trouble(s, &e),
        }
        Ok(())
    }

    /// AnimatedModel.setCharacter of anything else
    pub fn clear_animal(&mut self) {
        self.character = None;
        self.animal = None;
    }

    pub fn report_event(&mut self, event: &str) {
        if let Some(a) = &mut self.animal {
            a.context.report_event(event);
        }
    }

    /// AnimatedModel.update, `dt` seconds after the last one, and what the Drawer takes of it
    pub fn draw(&mut self, s: &Rc<JavaStatics>, animate: bool, dt: f32) -> Option<AvatarDraw> {
        let a = self.animal.as_mut()?;
        if animate || a.last.is_none() {
            if let Err(e) = a.step(&mut self.vars, dt) {
                self.animal = None;
                self.trouble(s, &e);
                return None;
            }
        }
        a.last.clone()
    }

    fn trouble(&self, s: &Rc<JavaStatics>, e: &str) {
        let set = self.anim_set.as_deref().unwrap_or("player-avatar");
        let line = format!("the model of {set} in a window: {e}");
        s.state.live_animals.trouble.borrow_mut().push(line);
    }
}

impl Animated {
    fn update(&mut self, vars: &mut Variables, dt: f32) -> Result<(), String> {
        let mut owner = Owner {
            context: &mut self.context,
            vars,
        };
        let mut env = Env {
            owner: &mut owner,
            rand: &mut self.rand,
        };
        self.animator.update(dt, &mut env)
    }

    fn step(&mut self, vars: &mut Variables, dt: f32) -> Result<(), String> {
        if self.context.update(&View(vars)) {
            // actionStateChanged
            let root = self.context.get_current_state_name();
            let children = self.context.get_child_state_names();
            self.animator.set_state_names(&root, &children)?;
        }
        self.update(vars, dt)?;
        {
            let mut owner = Owner {
                context: &mut self.context,
                vars,
            };
            let mut env = Env {
                owner: &mut owner,
                rand: &mut self.rand,
            };
            self.animator.update_animation_player(dt, &mut env)?;
        }
        let clips = &self.assets.clips;
        let skin = clips.skinning_data().ok_or("no skeleton")?;
        let first = self.player.standard_pose_needs_first_frame(skin);
        self.animator
            .calculate_deferred_movement_with_normalization(&mut self.player, first)?;
        self.player
            .update_standard_pose_from_clips(clips, self.animator.tracks(), true)?;
        let pose: SkeletonPose = self.player.standard_pose().ok_or("no pose")?.clone();
        self.last = Some(AvatarDraw(Rc::new(AnimalDraw {
            key: None,
            at: [0.0; 3],
            angle: 0.0,
            forward: [0.0; 2],
            scale: self.scale,
            mesh: self.mesh.clone(),
            texture: self.texture.clone(),
            pose: Rc::new(pose),
            clips: clips.clone(),
        })));
        Ok(())
    }
}
