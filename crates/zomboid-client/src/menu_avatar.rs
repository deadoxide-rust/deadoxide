//! Desktop rendering for the original main-menu `UI3DModel` avatar previews.
//! The Lua UI remains authoritative for placement and draw ordering.
use std::{collections::HashMap, path::Path, rc::Rc};

use crate::ui_gpu::{OverlayPixels, UiGpuOverlay};

use zomboid_engine::zombie::{
    core::skinnedmodel::{
        animation::{
            animation_clips::AnimationClips, animation_track::AnimationTrack, pose::SkeletonPose,
        },
        model::{
            jassimp::{
                imported_skinned_mesh::ImportedSkinnedMesh,
                processed_ai_scene::{ProcessedAiScene, ProcessedAiSceneParams},
            },
            skinning_data::SkinningData,
        },
    },
    lua::client_boot::MenuSession,
    ui::ui_3d_model::{MenuAvatar, MenuAvatarClothing, MenuAvatarFeature, SavedLook},
    zomboid_file_system::ZomboidFileSystem,
};

use crate::character_renderer::{
    equipment_visual::{EquipmentAssetLoader, EquipmentVisual},
    load_body_texture, CharacterRenderer, CharacterView, UiModelCamera,
};
use crate::desktop_animals::{load_mesh, scale, Mesh};
use crate::zombie_outfit_visual::{ZombieOutfitVisual, ZombieOutfitVisualLoader};
use zomboid_engine::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use zomboid_engine::zombie::lua::animals::avatar::AvatarDraw;
use zomboid_engine::zombie::lua::animals::draw::AnimalDraw;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct FrameKey {
    animal: Option<AvatarDraw>,
    saved: Option<Rc<SavedLook>>,
    appearance: (bool, String),
    hair: Option<MenuAvatarFeature>,
    beard: Option<MenuAvatarFeature>,
    clothing: Vec<MenuAvatarClothing>,
    viewport: [i32; 2],
    angle: [u32; 2],
    zoom: u32,
    offset: [u32; 2],
    direction: Option<&'static str>,
    isometric: bool,
}

impl From<&MenuAvatar> for FrameKey {
    fn from(a: &MenuAvatar) -> Self {
        Self {
            animal: a.animal.clone(),
            saved: a.saved.clone(),
            appearance: (a.female, a.skin_texture.clone()),
            hair: a.hair.clone(),
            beard: a.beard.clone(),
            clothing: a.clothing.clone(),
            viewport: [a.rect[2], a.rect[3]],
            angle: [a.angle.0.to_bits(), a.angle.1.to_bits()],
            zoom: a.zoom.to_bits(),
            offset: [a.offset.0.to_bits(), a.offset.1.to_bits()],
            direction: a.direction,
            isometric: a.isometric,
        }
    }
}

/// A drawn figure: on the GPU that also draws the UI, or its pixels (a screenshot's own device).
enum Preview {
    Gpu(wgpu::Texture),
    Rgba(Vec<u8>),
}

struct BodyAsset {
    mesh: Rc<ImportedSkinnedMesh>,
    skin: Rc<SkinningData>,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct EquipmentKey {
    female: bool,
    hair: Option<MenuAvatarFeature>,
    beard: Option<MenuAvatarFeature>,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct OutfitKey {
    saved: Option<Rc<SavedLook>>,
    female: bool,
    skin: String,
    clothing: Vec<MenuAvatarClothing>,
}

/// Long-lived renderer/assets plus pixel cache: unchanged Lua preview models do no import, skin upload or draw work.
struct MenuAvatarPreviews {
    clips: Rc<AnimationClips>,
    bodies: HashMap<bool, BodyAsset>,
    renderers: HashMap<(bool, String), CharacterRenderer>,
    equipment_loaders: HashMap<bool, EquipmentAssetLoader>,
    equipment_cache: HashMap<EquipmentKey, Vec<EquipmentVisual>>,
    outfit_loader: Option<ZombieOutfitVisualLoader>,
    outfit_cache: HashMap<OutfitKey, Rc<ZombieOutfitVisual>>,
    body_outfit: HashMap<(bool, String), OutfitKey>,
    images: HashMap<FrameKey, Preview>,
    animals: HashMap<(String, String), (Rc<Mesh>, CharacterRenderer)>,
    /// Seconds into the idle animation; None: the still pose of a screenshot
    idle_time: Option<f32>,
    root: std::path::PathBuf,
}

pub struct MenuAvatarSystem {
    root: std::path::PathBuf,
    previews: Option<MenuAvatarPreviews>,
    headless_gpu: Option<(wgpu::Instance, wgpu::Device, wgpu::Queue)>,
    /// The clock of the window's figures, and when they were last drawn
    started: std::time::Instant,
    drawn: Option<std::time::Instant>,
}

impl MenuAvatarSystem {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            previews: None,
            headless_gpu: None,
            started: std::time::Instant::now(),
            drawn: None,
        }
    }

    /// A figure of the window has to be drawn again: UIManager draws the UI `optionUIRenderFPS` times a second.
    pub fn moves(&self, avatars: &[MenuAvatar], ui_fps: i32) -> bool {
        avatars.iter().any(|a| a.animate)
            && self
                .drawn
                .is_none_or(|t| t.elapsed().as_secs_f32() * ui_fps.max(1) as f32 >= 1.0)
    }

    fn init_headless_gpu(&mut self) -> Result<(), String> {
        if self.headless_gpu.is_some() {
            return Ok(());
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(|e| e.to_string())?;
        self.headless_gpu = Some((instance, device, queue));
        Ok(())
    }

    pub fn render_headless<'a>(
        &'a mut self,
        session: &MenuSession,
    ) -> Result<Vec<UiGpuOverlay<'a>>, String> {
        let avatars = session.menu_avatars();
        if avatars.is_empty() {
            return Ok(Vec::new());
        }
        self.init_headless_gpu()?;
        if self.previews.is_none() {
            self.previews = Some(MenuAvatarPreviews::new(&self.root)?);
        }
        let (_, device, queue) = self
            .headless_gpu
            .as_ref()
            .ok_or("menu avatar GPU invariant")?;
        self.previews
            .as_mut()
            .ok_or("menu avatar preview initialization invariant")?
            .render(&avatars, device, queue, true)
    }

    pub fn render_with_device<'a>(
        &'a mut self,
        session: &MenuSession,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<UiGpuOverlay<'a>>, String> {
        let avatars = session.menu_avatars();
        if avatars.is_empty() {
            return Ok(Vec::new());
        }
        if self.previews.is_none() {
            self.previews = Some(MenuAvatarPreviews::new(&self.root)?);
        }
        let moves = self.moves(&avatars, session.core_option_int("optionUiRenderFps"));
        let previews = self
            .previews
            .as_mut()
            .ok_or("menu avatar preview initialization invariant")?;
        if moves || previews.idle_time.is_none() {
            // a moving figure is another picture each time
            previews.images.clear();
            previews.idle_time = Some(self.started.elapsed().as_secs_f32());
            self.drawn = Some(std::time::Instant::now());
        }
        previews.render(&avatars, device, queue, false)
    }
}

impl MenuAvatarPreviews {
    pub fn new(root: &Path) -> Result<Self, String> {
        let fs = ZomboidFileSystem::init_again(root)?;
        let clips = AnimationClips::shared_with_keyframes(&fs, "Human")?;
        Ok(Self {
            clips,
            bodies: HashMap::new(),
            renderers: HashMap::new(),
            equipment_loaders: HashMap::new(),
            equipment_cache: HashMap::new(),
            outfit_loader: None,
            outfit_cache: HashMap::new(),
            body_outfit: HashMap::new(),
            images: HashMap::new(),
            animals: HashMap::new(),
            idle_time: None,
            root: root.to_owned(),
        })
    }

    fn render<'a>(
        &'a mut self,
        avatars: &[MenuAvatar],
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        read_back: bool,
    ) -> Result<Vec<UiGpuOverlay<'a>>, String> {
        let mut keys = Vec::with_capacity(avatars.len());
        for avatar in avatars {
            let key = FrameKey::from(avatar);
            if !self.images.contains_key(&key) {
                let picture = self.render_one(avatar, device, queue)?;
                let picture = if read_back {
                    Preview::Rgba(CharacterRenderer::read_preview(device, queue, &picture)?)
                } else {
                    Preview::Gpu(picture)
                };
                if self.images.len() >= 64 {
                    self.images.clear();
                }
                self.images.insert(key.clone(), picture);
            }
            keys.push((key, avatar.draw_index, avatar.rect));
        }
        Ok(keys
            .into_iter()
            .filter_map(|(key, index, rect)| {
                self.images.get(&key).map(|picture| UiGpuOverlay {
                    draw_index: index,
                    rect,
                    pixels: match picture {
                        Preview::Gpu(tex) => OverlayPixels::Gpu(tex),
                        Preview::Rgba(rgba) => OverlayPixels::Rgba(rgba),
                    },
                })
            })
            .collect())
    }

    fn body(&mut self, female: bool) -> Result<&BodyAsset, String> {
        if !self.bodies.contains_key(&female) {
            let name = if female { "FemaleBody" } else { "MaleBody" };
            let path = self
                .root
                .join("media/models_X/Skinned")
                .join(format!("{name}.x"));
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let imported = zomboid_engine::native::assimp::import_file(
                &path.to_string_lossy(),
                &bytes,
                "mesh",
            )?;
            let processed = ProcessedAiScene::process(&ProcessedAiSceneParams::create(&imported))?;
            let mesh = processed
                .skinned_mesh
                .ok_or_else(|| format!("missing original {name} mesh"))?;
            let skeleton = processed
                .skeleton
                .ok_or_else(|| format!("missing original {name} skeleton"))?;
            let skin = SkinningData::new(
                skeleton.clips,
                skeleton.bind_pose,
                skeleton.inv_bind_pose,
                &skeleton.skin_offset_matrices,
                skeleton.skeleton_hierarchy,
                skeleton.bone_indices,
            )?;
            self.bodies.insert(
                female,
                BodyAsset {
                    mesh: Rc::new(mesh),
                    skin: Rc::new(skin),
                },
            );
        }
        self.bodies
            .get(&female)
            .ok_or("menu avatar body cache invariant".into())
    }

    fn render_one(
        &mut self,
        a: &MenuAvatar,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<wgpu::Texture, String> {
        if let Some(animal) = &a.animal {
            return self.render_animal(a, &animal.0, device, queue);
        }
        let key = (a.female, a.skin_texture.clone());
        if !self.renderers.contains_key(&key) {
            let (rgba, w, h) = load_body_texture(&self.root, &a.skin_texture)?;
            let mesh = Rc::clone(&self.body(a.female)?.mesh);
            let renderer = CharacterRenderer::new(
                device,
                queue,
                wgpu::TextureFormat::Rgba8Unorm,
                &mesh,
                &rgba,
                (w, h),
            )?;
            self.renderers.insert(key.clone(), renderer);
        }
        self.body(a.female)?;
        let source = self
            .clips
            .skinning_data()
            .ok_or("menu avatar: missing Human animation skeleton")?;
        let target = Rc::clone(
            &self
                .bodies
                .get(&a.female)
                .ok_or("menu avatar body cache invariant")?
                .skin,
        );
        let clip = self
            .clips
            .get_full("Bob_Idle")?
            .ok_or("menu avatar: original Bob_Idle clip is missing")?;
        let mut idle = AnimationTrack::alloc(1);
        idle.start_clip(clip, true, 5.0);
        idle.set_blend_weight(1.0);
        match self.idle_time {
            // player-avatar/idle/Idle.xml: m_SpeedScale
            Some(seconds) => idle.advance(seconds * 0.24 % idle.get_duration()),
            None => idle.move_current_time_value_to_fraction(0.2),
        }
        let pose = SkeletonPose::sample_bound_pose(source, &[idle], None, true, None)?;
        let palette = pose.skin_transforms(source, &target)?;
        let equipment_key = EquipmentKey {
            female: a.female,
            hair: a.hair.clone(),
            beard: a.beard.clone(),
        };
        if !self.equipment_cache.contains_key(&equipment_key) {
            if !self.equipment_loaders.contains_key(&a.female) {
                self.equipment_loaders
                    .insert(a.female, EquipmentAssetLoader::new(&self.root, a.female)?);
            }
            let loader = self
                .equipment_loaders
                .get(&a.female)
                .ok_or("menu avatar equipment loader invariant")?;
            let mut visuals = Vec::new();
            for feature in [&a.hair, &a.beard].into_iter().flatten() {
                match loader.load_menu_feature(
                    &feature.model,
                    &feature.texture,
                    feature.tint,
                    source,
                ) {
                    Ok(visual) => visuals.push(visual),
                    Err(error) => log::warn!("menu hair/beard {} skipped: {error}", feature.model),
                }
            }
            if self.equipment_cache.len() >= 64 {
                self.equipment_cache.clear();
            }
            self.equipment_cache.insert(equipment_key.clone(), visuals);
        }
        let outfit_key = OutfitKey {
            saved: a.saved.clone(),
            female: a.female,
            skin: a.skin_texture.clone(),
            clothing: a.clothing.clone(),
        };
        if !self.outfit_cache.contains_key(&outfit_key) {
            if self.outfit_loader.is_none() {
                self.outfit_loader = Some(ZombieOutfitVisualLoader::new(&self.root)?);
            }
            let loader = self
                .outfit_loader
                .as_mut()
                .ok_or("menu outfit loader invariant")?;
            let items = a
                .clothing
                .iter()
                .map(|clothing| ItemVisual {
                    full_type: clothing.asset.clone(),
                    clothing_item_name: clothing.asset.clone(),
                    tint: Some(clothing.tint.map(i32::from)),
                    texture_choice: clothing.texture_choice.map_or(-1, |v| v as i32),
                    base_texture: clothing.base_texture.map_or(-1, |v| v as i32),
                    ..ItemVisual::default()
                })
                .collect::<Vec<_>>();
            let outfit = if let Some(saved) = &a.saved {
                let mut human = saved.human.clone();
                human.skin_texture_name = Some(a.skin_texture.clone());
                loader.load_with_human(a.female, &human, &saved.worn, source)?
            } else {
                loader.load(a.female, &a.skin_texture, &items, source)?
            };
            for skipped in &outfit.omitted {
                log::warn!("menu clothing omitted: {skipped}");
            }
            if self.outfit_cache.len() >= 64 {
                self.outfit_cache.clear();
                self.body_outfit.clear();
            }
            self.outfit_cache
                .insert(outfit_key.clone(), Rc::new(outfit));
        }
        if self.body_outfit.get(&(a.female, a.skin_texture.clone())) != Some(&outfit_key) {
            let outfit = self
                .outfit_cache
                .get(&outfit_key)
                .ok_or("menu outfit cache invariant")?;
            self.renderers
                .get_mut(&key)
                .ok_or("menu avatar renderer cache invariant")?
                .set_body_texture(device, queue, &outfit.rgba, outfit.size)?;
            self.body_outfit
                .insert((a.female, a.skin_texture.clone()), outfit_key.clone());
        }
        let mut equipment = self
            .outfit_cache
            .get(&outfit_key)
            .ok_or("menu outfit cache invariant")?
            .equipment
            .clone();
        equipment.extend(
            self.equipment_cache
                .get(&equipment_key)
                .ok_or("menu avatar equipment cache invariant")?
                .iter()
                .cloned(),
        );
        let view = view_of(a)?;
        let renderer = self
            .renderers
            .get_mut(&key)
            .ok_or("menu avatar renderer cache invariant")?;
        renderer.set_equipment(device, queue, wgpu::TextureFormat::Rgba8Unorm, &equipment)?;
        renderer.render_preview(device, queue, &palette, view, &pose, source)
    }
}

impl MenuAvatarPreviews {
    fn render_animal(
        &mut self,
        a: &MenuAvatar,
        d: &AnimalDraw,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<wgpu::Texture, String> {
        let view = view_of(a)?;
        let look = (d.mesh.clone(), d.texture.clone());
        if !self.animals.contains_key(&look) {
            let mesh = Rc::new(load_mesh(&self.root, &d.mesh)?);
            let (rgba, w, h) = load_body_texture(&self.root, &d.texture)?;
            let format = wgpu::TextureFormat::Rgba8Unorm;
            let made = CharacterRenderer::new(device, queue, format, &mesh.0, &rgba, (w, h))?;
            self.animals.insert(look.clone(), (mesh, made));
        }
        let (mesh, renderer) = self.animals.get_mut(&look).ok_or("animal cache")?;
        let source = (d.clips.skinning_data()).ok_or("an animal without a skeleton")?;
        let mut palette = d.pose.skin_transforms(source, &mesh.1)?;
        for m in &mut palette {
            scale(m, d.scale);
        }
        renderer.render_preview(device, queue, &palette, view, &d.pose, source)
    }
}

/// UI3DModel.Drawer: the camera and the lights of a model
fn view_of(a: &MenuAvatar) -> Result<CharacterView, String> {
    let [_, _, rw, rh] = a.rect;
    if rw <= 0 || rh <= 0 {
        return Err("menu avatar: invalid UI3DModel rectangle".into());
    }
    // AnimationPlayer.getRenderedAngle after ModelInstance.SetForceDir(angle): setTargetAndCurrentDirection
    // stores Vector2.getDirection(x, y) (atan2 wrapped to [-PI, PI]); the rendered angle adds PI / 2
    let angle = zomboid_engine::zombie::core::math::pz_math::wrap(
        a.angle.1.atan2(a.angle.0),
        -std::f32::consts::PI,
        std::f32::consts::PI,
    ) + std::f32::consts::FRAC_PI_2;
    // UI3DModel.Drawer.render: `size = isometric ? 22 : 25; size -= zoom`; Drawer.init: the y offset is
    // `isometric ? -0.45 : -0.5` unless the element's yOffset is non-zero
    let size_v = if a.isometric { 22.0 } else { 25.0 } - a.zoom;
    let y_offset = if a.offset.1 != 0.0 {
        a.offset.1
    } else if a.isometric {
        -0.45
    } else {
        -0.5
    };
    Ok(CharacterView {
        position: [0.0, 0.0, 0.0],
        rendered_angle: angle,
        camera_center: [0.0; 2],
        zoom: 1.0,
        viewport: (rw as u32, rh as u32),
        alpha: 1.0,
        ambient: 1.0,
        // AnimatedModel.DoRender: a UI3DModel's default lights (no setAmbient/setLights)
        lights: Some(
            zomboid_engine::zombie::core::skinnedmodel::shader::shader::ui_model_lights(angle),
        ),
        square_depth: None,
        ui_camera: Some(UiModelCamera {
            size_v,
            isometric: a.isometric,
            offset: [a.offset.0, y_offset, 0.0],
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    impl MenuAvatarPreviews {
        fn pixels(
            &mut self,
            avatar: &MenuAvatar,
            device: &wgpu::Device,
            queue: &wgpu::Queue,
        ) -> Result<Vec<u8>, String> {
            let picture = self.render_one(avatar, device, queue)?;
            CharacterRenderer::read_preview(device, queue, &picture)
        }
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 and a WGPU adapter (PZ_ROOT)"]
    fn headless_menu_human_skin_changes_are_visible() -> Result<(), String> {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| e.to_string())?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| e.to_string())?;
        let mut previews = MenuAvatarPreviews::new(&root)?;
        let avatar = |skin_texture: &str| MenuAvatar {
            animal: None,
            rect: [0, 0, 256, 420],
            animate: true,
            saved: None,
            female: false,
            skin_texture: skin_texture.into(),
            hair: None,
            beard: None,
            clothing: Vec::new(),
            angle: (0.0, 1.0),
            isometric: true,
            zoom: 14.0,
            offset: (0.0, 0.0),
            direction: Some("E"),
            draw_index: 0,
        };
        let first = previews.pixels(&avatar("MaleBody01"), &device, &queue)?;
        let fifth = previews.pixels(&avatar("MaleBody05"), &device, &queue)?;
        assert!(
            first.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
            "MaleBody01 preview is fully transparent"
        );
        assert!(
            fifth.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
            "MaleBody05 preview is fully transparent"
        );
        assert_ne!(
            first, fifth,
            "different installed body textures produced identical avatar images"
        );

        let female = MenuAvatar {
            female: true,
            isometric: false,
            zoom: -3.0,
            ..avatar("FemaleBody01")
        };
        let body = previews.pixels(&female, &device, &queue)?;
        assert!(
            body.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
            "FemaleBody01 preview is fully transparent"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 and a WGPU adapter (PZ_ROOT)"]
    fn headless_menu_hair_beard_and_clothing_changes_are_visible() -> Result<(), String> {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").ok_or("PZ_ROOT")?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| e.to_string())?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| e.to_string())?;
        let mut previews = MenuAvatarPreviews::new(&root)?;
        let base = MenuAvatar {
            animal: None,
            rect: [0, 0, 300, 460],
            animate: true,
            saved: None,
            female: false,
            skin_texture: "MaleBody01".into(),
            hair: None,
            beard: None,
            clothing: Vec::new(),
            angle: (0.0, 1.0),
            // CharacterCreationAvatar.setFacePreview(true) on the avatar panel (setIsometric(false))
            isometric: false,
            zoom: 14.0,
            offset: (0.0, -0.85),
            direction: Some("E"),
            draw_index: 0,
        };
        let body = previews.pixels(&base, &device, &queue)?;
        let hair = MenuAvatar {
            hair: Some(MenuAvatarFeature {
                model: "skinned/hair/m_hair_crewcut".into(),
                texture: "F_Hair_White".into(),
                tint: [160, 70, 20],
            }),
            ..base.clone()
        };
        let with_hair = previews.pixels(&hair, &device, &queue)?;
        assert!(
            with_hair.as_chunks::<4>().0.iter().any(|p| p[3] != 0),
            "hair preview is fully transparent"
        );
        assert_ne!(body, with_hair, "adding hair did not change preview pixels");
        let tinted_hair = MenuAvatar {
            hair: Some(MenuAvatarFeature {
                tint: [20, 80, 190],
                ..hair.hair.clone().ok_or("missing test hair")?
            }),
            ..base.clone()
        };
        let with_tinted_hair = previews.pixels(&tinted_hair, &device, &queue)?;
        assert_ne!(
            with_hair, with_tinted_hair,
            "hair tint did not change preview pixels"
        );

        let beard = MenuAvatar {
            beard: Some(MenuAvatarFeature {
                model: "skinned/beards/bob_beard_full".into(),
                texture: "F_Hair_White".into(),
                tint: [90, 45, 20],
            }),
            ..base.clone()
        };
        let with_beard = previews.pixels(&beard, &device, &queue)?;
        assert_ne!(
            body, with_beard,
            "adding a beard did not change preview pixels"
        );

        let apron = MenuAvatar {
            clothing: vec![MenuAvatarClothing {
                asset: "Apron_BBQ".into(),
                tint: [255; 3],
                texture_choice: Some(0),
                base_texture: None,
            }],
            ..base.clone()
        };
        let with_apron = previews.pixels(&apron, &device, &queue)?;
        assert_ne!(
            body, with_apron,
            "adding a garment did not change preview pixels"
        );
        let apron_variant = MenuAvatar {
            clothing: vec![MenuAvatarClothing {
                texture_choice: Some(1),
                ..apron.clothing[0].clone()
            }],
            ..base
        };
        let with_apron_variant = previews.pixels(&apron_variant, &device, &queue)?;
        assert_ne!(
            with_apron, with_apron_variant,
            "garment texture choice did not change preview pixels"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 and a WGPU adapter (PZ_ROOT)"]
    fn real_menu_profession_next_renders_initial_outfit_snapshot() -> Result<(), String> {
        let root = std::env::var_os("PZ_ROOT").map_or_else(
            || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."),
            std::path::PathBuf::from,
        );
        if !root.join("media/lua").is_dir() {
            return Err("PZ_ROOT does not point to the installed game".into());
        }
        let cache = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut session = MenuSession::boot(&root, &cache.path().to_string_lossy(), 0, false)?;
        session.enable_avatar_previews();
        session.states.states =
            vec![zomboid_engine::zombie::lua::client_boot::MenuState::MainScreen];
        session.states.loop_to_state = 0;
        for frame in 0..60 {
            session.mouse(0, 0, [false; 8], frame * 100);
            session.frame(true)?;
        }
        session.run_lua("MainScreen.instance.charCreationProfession:setVisible(true)")?;
        let mut now = 6000;
        for pressed in [false, true, false, false] {
            let mut buttons = [false; 8];
            buttons[0] = pressed;
            session.mouse(1228, 698, buttons, now);
            session.frame(true)?;
            now += 1100;
        }
        let avatars = session.menu_avatars();
        assert!(
            !avatars.is_empty(),
            "NEXT produced no live UI3DModel snapshot"
        );
        assert!(
            !avatars[0].clothing.is_empty(),
            "NEXT did not provide the initial outfit"
        );

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| e.to_string())?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(|e| e.to_string())?;
        let mut previews = MenuAvatarPreviews::new(&root)?;
        let layers = previews.render(&avatars, &device, &queue, true)?;
        assert!(
            !layers.is_empty(),
            "live menu avatar snapshot produced no compositing layer"
        );
        assert!(
            layers
                .iter()
                .any(|layer| matches!(layer.pixels, OverlayPixels::Rgba(rgba)
                    if rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0))),
            "real initial outfit preview is fully transparent"
        );
        Ok(())
    }
}
