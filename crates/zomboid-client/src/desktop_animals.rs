//! The animals the client draws, alive and dead: the session says which model, skin and pose (`lua::animals::draw`),
//! this file loads the files and draws them with the characters' renderer.
//!
//! `animalEffect.frag` is the characters' fragment shader word for word but for a constant nothing reads.
//! NOT PORTED: the blood and dirt on an animal, its shadow, the rope of a led one, the atlas of the corpses (a corpse is
//! drawn as a model, as the people's are), what the player does not see fading away.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

use zomboid_engine::native::assimp;
use zomboid_engine::org::lwjgl::util::vector::matrix4f::Matrix4f;
use zomboid_engine::zombie::core::skinnedmodel::model::jassimp::imported_skinned_mesh::ImportedSkinnedMesh;
use zomboid_engine::zombie::core::skinnedmodel::model::jassimp::processed_ai_scene::{
    ProcessedAiScene, ProcessedAiSceneParams,
};
use zomboid_engine::zombie::core::skinnedmodel::model::skinning_data::SkinningData;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::lua::animals::draw::AnimalDraw;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_scene::scene::SceneState;

use crate::character_renderer::equipment_visual::mesh_path;
use crate::character_renderer::{load_body_texture, CharacterRenderer, CharacterView};

/// Model ids: the zombies' are slots, the people's corpses' start at 1 << 31 (`desktop_corpses`).
const FIRST_ID: u64 = 1 << 40;
const FIRST_CORPSE: u64 = 1 << 41;
/// How far from the player an animal is drawn, in squares; more than the screen shows
const FAR: f32 = 60.0;
/// Models kept after they leave the view
const KEPT: usize = 64;

/// A mesh of `media/models_X` and a texture of `media/textures/Body`
type Look = (String, String);
pub(crate) type Mesh = (ImportedSkinnedMesh, SkinningData);
type Picture = (Vec<u8>, u32, u32);

/// The mesh when it was asked for, and the texture
struct Loaded {
    mesh: Option<Mesh>,
    picture: Picture,
}

pub(crate) fn load_mesh(root: &Path, name: &str) -> Result<Mesh, String> {
    let (path, _) = mesh_path(root, name)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let scene = assimp::import_file(&path.to_string_lossy(), &bytes, "mesh")?;
    let processed = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&scene))?;
    let missing = |what| format!("{}: no {what}", path.display());
    let mesh = processed.skinned_mesh.ok_or_else(|| missing("mesh"))?;
    let s = processed.skeleton.ok_or_else(|| missing("skeleton"))?;
    let skin = SkinningData::new(
        s.clips,
        s.bind_pose,
        s.inv_bind_pose,
        &s.skin_offset_matrices,
        s.skeleton_hierarchy,
        s.bone_indices,
    )?;
    Ok((mesh, skin))
}

fn load(root: &Path, (mesh, texture): &Look, with_mesh: bool) -> Result<Loaded, String> {
    let _t = zomboid_engine::perf::span("animal model load");
    Ok(Loaded {
        mesh: with_mesh.then(|| load_mesh(root, mesh)).transpose()?,
        picture: load_body_texture(root, texture)?,
    })
}

pub struct AnimalRenderers {
    jobs: SyncSender<(Look, bool)>,
    results: Receiver<Result<Loaded, String>>,
    pending: Option<(usize, Look)>,
    meshes: HashMap<String, Rc<Mesh>>,
    // shortcut: one texture on the GPU per animal, when flocks take too much memory share them by name
    actors: HashMap<usize, (Look, CharacterRenderer)>,
    /// What did not load, said once
    broken: HashSet<Look>,
    /// This frame's, with their model ids
    pub draws: Vec<(usize, AnimalDraw)>,
}

impl AnimalRenderers {
    pub fn new(root: &Path) -> Result<Self, String> {
        let root: PathBuf = root.to_owned();
        let (jobs, rx) = mpsc::sync_channel::<(Look, bool)>(1);
        let (tx, results) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("animal-models".into())
            .spawn(move || {
                while let Ok((look, with_mesh)) = rx.recv() {
                    if tx.send(load(&root, &look, with_mesh)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("starting the animals' loader: {e}"))?;
        Ok(Self {
            jobs,
            results,
            pending: None,
            meshes: HashMap::new(),
            actors: HashMap::new(),
            broken: HashSet::new(),
            draws: Vec::new(),
        })
    }

    pub fn show(&mut self, draws: Vec<AnimalDraw>) {
        let mut taken = HashSet::new();
        self.draws.clear();
        for d in draws {
            let mut id = match d.key {
                Some(key) => FIRST_ID | u64::from(key),
                // where it lies; two in one place follow each other
                None => {
                    let place = u64::from(d.at[0].to_bits().rotate_left(16) ^ d.at[1].to_bits());
                    FIRST_CORPSE | place
                }
            };
            while !taken.insert(id) {
                id += 1;
            }
            self.draws.push((id as usize, d));
        }
    }

    /// Takes what the loader finished and asks it for the next model in view that is missing.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &CharacterRenderer,
        in_view: impl Fn([f32; 3]) -> bool,
    ) -> Result<(), String> {
        if self.actors.len() > KEPT {
            let draws = &self.draws;
            self.actors
                .retain(|id, _| draws.iter().any(|(drawn, _)| drawn == id));
        }
        if self.pending.is_some() {
            let loaded = match self.results.try_recv() {
                Ok(loaded) => loaded,
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => return Err("the animals' loader stopped".into()),
            };
            if let Some((id, look)) = self.pending.take() {
                if let Err(e) = self.keep(device, queue, shared, id, &look, loaded) {
                    log::warn!("the animal {} with {}: {e}", look.0, look.1);
                    self.broken.insert(look);
                }
            }
        }
        let missing = self.draws.iter().find_map(|(id, d)| {
            let look = (d.mesh.clone(), d.texture.clone());
            let has = self.actors.get(id).is_some_and(|(l, _)| *l == look);
            (!has && !self.broken.contains(&look) && in_view(d.at)).then_some((*id, look))
        });
        if let Some((id, look)) = missing {
            let with_mesh = !self.meshes.contains_key(&look.0);
            self.jobs
                .send((look.clone(), with_mesh))
                .map_err(|_| "the animals' loader stopped")?;
            self.pending = Some((id, look));
        }
        Ok(())
    }

    fn keep(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &CharacterRenderer,
        id: usize,
        look: &Look,
        loaded: Result<Loaded, String>,
    ) -> Result<(), String> {
        let Loaded { mesh, picture } = loaded?;
        if let Some(mesh) = mesh {
            self.meshes.insert(look.0.clone(), Rc::new(mesh));
        }
        let mesh = self.meshes.get(&look.0).ok_or("no mesh")?;
        let (rgba, w, h) = &picture;
        let model = shared.new_sharing(device, queue, &mesh.0, rgba, (*w, *h))?;
        self.actors.insert(id, (look.clone(), model));
        Ok(())
    }

    /// Draws one of `draws`; one whose model is not there yet is not drawn.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        index: usize,
        view: CharacterView,
    ) -> Result<(), String> {
        let Some((id, d)) = self.draws.get(index) else {
            return Ok(());
        };
        let Some((look, model)) = self.actors.get_mut(id) else {
            return Ok(());
        };
        let Some(mesh) = self.meshes.get(&look.0) else {
            return Ok(());
        };
        let source = d
            .clips
            .skinning_data()
            .ok_or("an animal without a skeleton")?;
        let mut palette = d.pose.skin_transforms(source, &mesh.1)?;
        for m in &mut palette {
            scale(m, d.scale);
        }
        model.render_equipped(
            device,
            queue,
            encoder,
            target,
            &palette,
            view,
            Some(depth),
            &d.pose,
            source,
        )
    }
}

/// `Shader.setScale(finalScale)`: the vertex shader's factor on the skinned position
pub(crate) fn scale(m: &mut Matrix4f, by: f32) {
    for v in [
        &mut m.m00, &mut m.m01, &mut m.m02, &mut m.m03, &mut m.m10, &mut m.m11, &mut m.m12,
        &mut m.m13, &mut m.m20, &mut m.m21, &mut m.m22, &mut m.m23,
    ] {
        *v *= by;
    }
}

/// The corpses of each chunk, as they were at its revision
#[derive(Default)]
pub struct AnimalCorpses(HashMap<(i32, i32), (u64, Vec<AnimalDraw>)>);

impl AnimalCorpses {
    /// The animals and their corpses around the player, for the scene to draw.
    pub fn draws(
        &mut self,
        session: &MenuSession,
        st: &SceneState,
        revisions: &HashMap<(i32, i32), u64>,
    ) -> Vec<AnimalDraw> {
        let Some(p) = &session.world_load.player0 else {
            return Vec::new();
        };
        let (px, py) = {
            let p = p.player.borrow();
            (p.character.moving.x, p.character.moving.y)
        };
        let near = |at: [f32; 3]| (at[0] - px).abs() < FAR && (at[1] - py).abs() < FAR;
        let mut all = session.draw_animals(near);
        self.0.retain(|at, _| revisions.contains_key(at));
        for c in &st.chunks {
            let at = (c.wx, c.wy);
            let Some(&revision) = revisions.get(&at) else {
                continue;
            };
            if self.0.get(&at).is_none_or(|(seen, _)| *seen != revision) {
                let levels = c.get_min_level()..=c.get_max_level();
                let squares = levels
                    .flat_map(|z| (0..64).filter_map(move |i| c.get_grid_square(i % 8, i / 8, z)));
                let saves = squares.filter_map(|s| s.save.as_ref());
                let bodies = saves.flat_map(|s| &s.static_moving_objects);
                let animals = bodies.filter(|b: &&IsoDeadBody| b.animal.is_some());
                let draws = animals
                    .filter_map(|b| session.draw_animal_corpse(b))
                    .collect();
                self.0.insert(at, (revision, draws));
            }
            if let Some((_, draws)) = self.0.get(&at) {
                all.extend(draws.iter().filter(|d| near(d.at)).cloned());
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The factor reaches the turn and the place of a bone, and leaves the last row alone.
    #[test]
    fn a_calf_is_a_smaller_cow() {
        let mut m = Matrix4f::new();
        (m.m03, m.m13) = (2.0, -4.0);
        scale(&mut m, 0.5);
        assert_eq!((m.m00, m.m11, m.m22, m.m33), (0.5, 0.5, 0.5, 1.0));
        assert_eq!((m.m03, m.m13), (1.0, -2.0));
    }

    /// Every body the animals' scripts name loads from the player's files, with one bone list for its skin.
    #[test]
    fn the_games_own_animal_meshes_load() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let file = root.join("media/scripts/generated/models_animals.txt");
        let Ok(script) = std::fs::read_to_string(&file) else {
            eprintln!("skipped: no {}", file.display());
            return Ok(());
        };
        let meshes: HashSet<&str> = script
            .lines()
            .filter_map(|l| l.trim().strip_prefix("mesh = "))
            .map(|m| m.trim_end_matches(','))
            .collect();
        assert!(meshes.len() > 40, "{}", meshes.len());
        for name in meshes {
            let (mesh, skin) = load_mesh(&root, name).map_err(|e| format!("{name}: {e}"))?;
            assert!(!mesh.elements.is_empty(), "{name}");
            assert!(skin.num_bones() > 0, "{name}");
        }
        Ok(())
    }
}
