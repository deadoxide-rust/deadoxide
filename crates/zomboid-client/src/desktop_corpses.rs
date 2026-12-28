//! The corpses the client draws: those of the resident chunks (`IsoGridSquare.staticMovingObjects`) and those on their way
//! to the scene that owns the chunks.
//!
//! The original draws a corpse once into an atlas (`DeadBodyAtlas`: animation set `zombie`, state `onground`, time 0) and
//! puts that picture on the ground, lit by its square. Here the same pose is drawn as a model, lit as the zombies are.
//! NOT PORTED: the atlas, the shadow, skeletons and the later rot stages.
use crate::desktop_zombies::VisualKey;
use std::{collections::HashMap, rc::Rc};
use zomboid_engine::zombie::core::skinnedmodel::animation::pose::SkeletonPose;
use zomboid_engine::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_scene::scene::{corpses::CorpseDrop, Scene};

/// Model ids at and above this are corpses, below it zombie slots.
const FIRST_ID: usize = 1 << 31;

pub struct Corpse {
    pub id: usize,
    pub position: [f32; 3],
    /// `IsoDeadBody.angle`
    pub angle: f32,
    pub on_front: bool,
    /// `diedBoneTransforms`: as a ragdoll stopped
    pub ragdoll: Option<SkeletonPose>,
    pub(crate) visual: VisualKey,
}

impl Corpse {
    fn is(&self, body: &IsoDeadBody) -> bool {
        self.position == [body.moving.x, body.moving.y, body.moving.z] && self.angle == body.angle
    }
}

/// The revision a chunk was read at, and what lies there.
type ChunkCorpses = (u64, Vec<Rc<Corpse>>);

#[derive(Default)]
pub struct Corpses {
    chunks: HashMap<(i32, i32), ChunkCorpses>,
    flying: Vec<Rc<Corpse>>,
    made: usize,
    /// The `place` of a corpse on its way into a container, not drawn for that long
    hidden: Option<([f32; 4], std::time::Instant)>,
}

impl Corpses {
    pub fn hide(&mut self, place: [f32; 4]) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        self.hidden = Some((place, until));
    }

    pub fn is_corpse(id: usize) -> bool {
        id >= FIRST_ID
    }

    fn make(
        &mut self,
        body: &IsoDeadBody,
        visual: VisualKey,
        skin: Option<&SkinningData>,
    ) -> Rc<Corpse> {
        self.made += 1;
        let bones = &body.died_bone_transforms;
        let ragdoll = skin.and_then(|s| SkeletonPose::from_saved_bones(s, bones));
        Rc::new(Corpse {
            id: FIRST_ID + self.made,
            position: [body.moving.x, body.moving.y, body.moving.z],
            angle: body.angle,
            on_front: body.fall_on_front,
            ragdoll,
            visual,
        })
    }

    /// A zombie that just became a corpse: drawn from here until its chunk has it. Returns its id.
    pub fn launch(&mut self, drop: &CorpseDrop, skin: Option<&SkinningData>) -> usize {
        let items = drop.garments.iter().map(|g| g.visual.clone()).collect();
        let corpse = self.make(&drop.body, VisualKey::of_body(&drop.body, items), skin);
        let id = corpse.id;
        self.flying.push(corpse);
        id
    }

    /// Reads the chunks that changed since the last frame.
    pub fn refresh(&mut self, scene: &Scene, skin: Option<&SkinningData>) {
        let mut old = std::mem::take(&mut self.chunks);
        for chunk in scene
            .state
            .iter()
            .flat_map(|st| &st.chunks)
            .map(|c| (c.wx, c.wy))
        {
            let revision = scene.fbo_chunk_revision(chunk.0, chunk.1);
            let before = match old.remove(&chunk) {
                Some(known) if known.0 == revision => {
                    self.chunks.insert(chunk, known);
                    continue;
                }
                Some((_, before)) => before,
                None => Vec::new(),
            };
            let mut now = Vec::new();
            for body in scene.corpses(chunk) {
                let look = VisualKey::of_body(body, body.item_visuals());
                // clothes taken from it show at once
                let same = |c: &&Rc<Corpse>| c.is(body) && c.visual.same_look(&look);
                let known = before.iter().find(same).cloned().or_else(|| {
                    let i = self.flying.iter().position(|c| c.is(body))?;
                    Some(self.flying.swap_remove(i))
                });
                now.push(known.unwrap_or_else(|| self.make(body, look, skin)));
            }
            self.chunks.insert(chunk, (revision, now));
        }
        self.flying.retain(|c| {
            let at = |v: f32| (v / 8.0).floor() as i32;
            self.chunks
                .contains_key(&(at(c.position[0]), at(c.position[1])))
        });
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rc<Corpse>> {
        let hidden = self.hidden.filter(|h| h.1 > std::time::Instant::now());
        self.chunks
            .values()
            .flat_map(|(_, c)| c)
            .chain(&self.flying)
            .filter(move |c| {
                let [x, y, z] = c.position;
                hidden.is_none_or(|(place, _)| place != [x, y, z, c.angle])
            })
    }

    pub fn get(&self, id: usize) -> Option<&Rc<Corpse>> {
        self.iter().find(|c| c.id == id)
    }
}
