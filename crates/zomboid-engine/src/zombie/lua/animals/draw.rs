//! What the client needs to draw an animal and an animal's corpse: the model and the skin AnimalVisual chooses, its
//! size and its pose.
use std::rc::Rc;

use super::{failed, on_all};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::characters::animals::animal_definitions::AnimalDefinitions;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::Key;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::core::skinnedmodel::animation::animation_track::AnimationTrack;
use crate::zombie::core::skinnedmodel::animation::pose::SkeletonPose;
use crate::zombie::iso::objects::animal_body::AnimalBody;
use crate::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use crate::zombie::lua::client_boot::MenuSession;
use crate::zombie::lua::exposer::JavaStatics;
use crate::zombie::lua::new_game_player;

/// One animal, or one animal's corpse, as a frame draws it
#[derive(Clone)]
pub struct AnimalDraw {
    /// None for a corpse
    pub key: Option<Key>,
    pub at: [f32; 3],
    /// AnimationPlayer.getRenderedAngle
    pub angle: f32,
    pub forward: [f32; 2],
    /// `ModelSlotRenderData.finalScale`
    pub scale: f32,
    /// The `mesh` of its model script
    pub mesh: String,
    /// The file of `media/textures/Body`, without its extension
    pub texture: String,
    pub pose: Rc<SkeletonPose>,
    /// The skeleton the pose is of
    pub clips: Rc<AnimationClips>,
}

/// `((KahluaTableImpl) getModData()).rawgetBool(name)`
fn flag(table: &KahluaTable, name: &str) -> bool {
    matches!(
        table.rawget(&LuaValue::String(name.into())),
        Some(LuaValue::Boolean(true))
    )
}

fn some(s: &Option<String>) -> Option<&String> {
    s.as_ref().filter(|s| !s.is_empty())
}

/// zombie.core.skinnedmodel.visual.AnimalVisual.getModelTest, then getSkinTexture, of a live animal
pub(super) fn look_of_live(a: &IsoAnimal) -> Option<(String, String)> {
    let def = &a.adef;
    let headless = flag(&a.mod_data, "headless");
    let mut skin = a.skin_texture.clone();
    let model = if a.should_be_skeleton {
        skin.clone_from(&def.texture_skeleton);
        match &def.body_model_skel_no_head_str {
            Some(model) if headless => Some(model),
            _ => def.body_model_skel_str.as_ref(),
        }
    } else {
        if some(&def.texture_skinned).is_some() && a.is_skin_removed() {
            skin.clone_from(&def.texture_skinned);
        }
        let fleece = def.body_model_fleece_str.as_ref();
        let grown = || a.data.wool_qty >= a.get_max_wool() / 2.0;
        match &def.body_model_headless_str {
            Some(model) if headless => Some(model),
            _ if some(&a.data.breed.wool_type).is_none() => def.body_model_str.as_ref(),
            _ if fleece.is_some() && (grown() || flag(&a.mod_data, "shouldBeBodyFleece")) => fleece,
            _ => def.body_model_str.as_ref(),
        }
    };
    // getSkinTexture
    let breed = &a.data.breed;
    let of_stage = match a.animal_rot_stage {
        _ if a.is_skin_removed() && some(&def.texture_skinned).is_some() => {
            some(&def.texture_skinned)
        }
        1 => some(&def.texture_rotten).or(some(&breed.rotten_texture)),
        2 => some(&def.texture_skeleton_bloody),
        3 => some(&def.texture_skeleton),
        _ => None,
    };
    Some((model?.clone(), of_stage.cloned().or(skin)?))
}

/// AnimalVisual.getModel, then getSkinTexture, of a corpse
fn look_of_corpse(
    def: &AnimalDefinitions,
    body: &IsoDeadBody,
    a: &AnimalBody,
) -> Option<(String, String)> {
    let flag = |name| body.moving.table.as_ref().is_some_and(|t| flag(t, name));
    let headless = flag("headless");
    let skin_removed = flag("skinned");
    // IsoDeadBody.isSkeleton of an animal
    let skeleton = match &body.moving.table {
        Some(t) => match t.rawget(&LuaValue::String("skeleton".into())) {
            Some(LuaValue::String(v)) => crate::java::equals_ignore_case("true", v),
            _ => false,
        },
        None => false,
    };
    let mut skin = a.skin_texture.clone();
    let bones = if skeleton || a.rot_stage > 1 {
        let no_head = def.body_model_skel_no_head_str.as_ref();
        no_head
            .filter(|_| headless)
            .or(def.body_model_skel_str.as_ref())
    } else {
        None
    };
    let model = if let Some(bones) = bones {
        skin.clone_from(&def.texture_skeleton);
        bones
    } else {
        if a.rot_stage == 1 && some(&body.rotten_texture).is_some() {
            skin.clone_from(&body.rotten_texture);
        }
        let fleece = def.body_model_fleece_str.as_ref();
        if let Some(fleece) = fleece.filter(|_| flag("shouldBeBodyFleece")) {
            fleece
        } else {
            if some(&def.texture_skinned).is_some() && skin_removed {
                skin.clone_from(&def.texture_skinned);
            }
            let cut = def.body_model_headless_str.as_ref();
            cut.filter(|_| headless).or(def.body_model_str.as_ref())?
        }
    };
    // getSkinTexture
    let of_stage = match a.rot_stage {
        _ if skin_removed && some(&def.texture_skinned).is_some() => some(&def.texture_skinned),
        1 => some(&def.texture_rotten).or(some(&body.rotten_texture)),
        2 => some(&def.texture_skeleton_bloody),
        3 => some(&def.texture_skeleton),
        _ => None,
    };
    Some((model.clone(), of_stage.cloned().or(skin)?))
}

/// The `mesh` of a model script
pub(super) fn mesh_of(s: &Rc<JavaStatics>, model: &str) -> Option<String> {
    let client = new_game_player::client(s).ok()?;
    let shared = new_game_player::shared(&client).ok()?;
    let script = shared.scripts.get_model_script(model)?;
    script.mesh_name.clone()
}

/// zombie.core.skinnedmodel.DeadBodyAtlas: the first frame of the `deadbody` state of the kind's animation set
fn dead_pose(
    s: &Rc<JavaStatics>,
    def: &AnimalDefinitions,
) -> Option<(Rc<SkeletonPose>, Rc<AnimationClips>)> {
    let set = def.animset.clone().unwrap_or_default();
    let known = s.state.live_animals.dead_poses.borrow().get(&set).cloned();
    if let Some(known) = known {
        return known;
    }
    let r = super::host::assets_of(s, &set, def.body_model_str.as_deref());
    let made = failed(s, r).flatten().and_then(|assets| {
        let pose = || -> Result<SkeletonPose, String> {
            let state = assets.anim_set.states.get("deadbody");
            let node = state.and_then(|state| state.nodes.first());
            let node = node.ok_or("no node in the state deadbody")?;
            let clip = assets.clips.get_full_required(&node.anim_name)?;
            let mut track = AnimationTrack::alloc(1);
            track.start_clip(clip, true, 0.0);
            track.set_blend_weight(1.0);
            let skin = assets.clips.skinning_data().ok_or("no skeleton")?;
            SkeletonPose::sample_bound_pose(skin, &[track], None, true, None)
        };
        match pose() {
            Ok(pose) => Some((Rc::new(pose), assets.clips.clone())),
            Err(e) => {
                let line = format!("the corpse of {set}: {e}");
                s.state.live_animals.trouble.borrow_mut().push(line);
                None
            }
        }
    });
    let mut all = s.state.live_animals.dead_poses.borrow_mut();
    all.insert(set, made.clone());
    made
}

impl MenuSession {
    /// The animals of the world where `seen` says so. One that comes into view gets its bones with its next update.
    pub fn draw_animals(&self, seen: impl Fn([f32; 3]) -> bool) -> Vec<AnimalDraw> {
        let s = &self.lm.statics;
        let shown = on_all(s, |live| {
            let keys: Vec<Key> = live.iter().map(|(k, _)| k).collect();
            let mut shown = Vec::new();
            for key in keys {
                let Some(a) = live.get_mut(key) else {
                    continue;
                };
                let at = [a.animal.x, a.animal.y, a.animal.z];
                let drawn = a.in_world && !a.deleted && seen(at);
                let forward = [a.forward.x, a.forward.y];
                let Some(anim) = a.anim.as_mut() else {
                    continue;
                };
                anim.visual = drawn;
                if !drawn {
                    continue;
                }
                let Some(pose) = anim.player.standard_pose().cloned() else {
                    continue;
                };
                let (angle, clips) = (anim.player.get_rendered_angle(), anim.shared_clips());
                let Some((model, texture)) = look_of_live(&a.animal) else {
                    continue;
                };
                shown.push(AnimalDraw {
                    key: Some(key),
                    at,
                    angle,
                    forward,
                    scale: a.animal.data.size,
                    mesh: model,
                    texture,
                    pose: Rc::new(pose),
                    clips,
                });
            }
            shown
        });
        let mut shown = failed(s, shown).unwrap_or_default();
        shown.retain_mut(|d| match mesh_of(s, &d.mesh) {
            Some(mesh) => {
                d.mesh = mesh;
                true
            }
            None => false,
        });
        shown
    }

    /// An animal's corpse; None for a person's
    pub fn draw_animal_corpse(&self, body: &IsoDeadBody) -> Option<AnimalDraw> {
        let s = &self.lm.statics;
        let a = body.animal.as_ref()?;
        crate::zombie::lua::exposed_animals::ensure_loaded(s).ok()?;
        let def = {
            let defs = s.state.animals.borrow();
            defs.animal_defs.as_ref()?.get(&a.kind).cloned()?
        };
        let (model, texture) = look_of_corpse(&def, body, a)?;
        let mesh = mesh_of(s, &model)?;
        let (pose, clips) = dead_pose(s, &def)?;
        Some(AnimalDraw {
            key: None,
            at: [body.moving.x, body.moving.y, body.moving.z],
            angle: body.angle + (std::f64::consts::PI / 2.0) as f32,
            forward: [body.angle.cos(), body.angle.sin()],
            scale: a.size,
            mesh,
            texture,
            pose,
            clips,
        })
    }
}
