//! The items lying on the ground (`IsoWorldInventoryObject.render`): the model `item_model_renderer` chooses, else the
//! item's picture. Files are read on a thread of their own, as the original loads its models; an item shows up when
//! its files are there.
//!
//! PLACEHOLDER: the picture of an item without a model is at the depth of its point (the original asks the tile depth
//! textures); items of one frame are drawn in one pass before the player, also those on a faded table; the chunk
//! textures' `HighResDepthMultiplier` is not applied; a picture named by `UseWorldItem` is the item's own.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use wgpu::util::DeviceExt as _;
use zomboid_content::atlas::{decode_png, PackPageCatalog};
use zomboid_engine::org::joml::matrix4f::Matrix4f;
use zomboid_engine::zombie::core::colors::Colors;
use zomboid_engine::zombie::core::skinnedmodel::model::item_model_renderer::{
    self as renderer, ItemModel,
};
use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::interpolate_light;
use zomboid_engine::zombie::inventory::inventory_item::InventoryItem;
use zomboid_engine::zombie::iso::chunk_save::ClassSave;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare as _;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::scripting::item::{Item, Value};
use zomboid_scene::cutaway_view::CutawayView;
use zomboid_scene::scene::{iso, Scene};

use crate::character_renderer::equipment_visual::{asset_path, EquipmentAssetLoader, StaticMesh};
use crate::character_renderer::{model_view_rows, vertex_data, CharacterView, Vertex};
use crate::world_depth::square_depth;
use crate::zombie_outfit_visual::{blend, colorize, stain, Rgba};

/// What a frame is drawn with.
pub struct GroundView<'a> {
    pub cursor_items: Vec<zomboid_engine::zombie::lua::placement::CursorItem>,
    pub size: (u32, u32),
    /// The camera's centre in world pixels, the display pixels per world pixel and the light without a light map.
    pub camera: [f32; 2],
    pub zoom: f32,
    pub ambient: f32,
    /// The camera character's x and y.
    pub center: [f32; 2],
    pub scene: &'a Scene,
    pub cutaway: &'a CutawayView,
}

/// One item: `position` is where it lies, `z` without the lift of its model.
struct GroundItem {
    position: [f32; 3],
    square: (i32, i32, i32),
    zoff: f32,
    on_carpet: bool,
    model: Option<(ItemModel, ImageKey)>,
    icon: ImageKey,
    icon_scale: f32,
    /// `IsoSprite.tintMod`
    icon_tint: [f32; 3],
}

/// A texture as SmartTexture makes it: the file and what is put over it.
#[derive(Clone, PartialEq, Eq, Hash)]
enum ImageKey {
    /// a texture of the packs, or a file of `media/textures`
    Icon(String),
    Model {
        name: String,
        world_static: bool,
        tint: [u32; 3],
        blood: u32,
        fluid: Option<(u32, [u32; 3])>,
    },
}

enum Job {
    Mesh(String),
    Image(ImageKey),
}

struct Image {
    rgba: Rgba,
    /// the tint is in the picture already (`tintMask`)
    tinted: bool,
    /// the picture in its untrimmed frame: offset and size, of a pack texture
    frame: [f32; 4],
}

enum Done {
    Mesh(String, Result<StaticMesh, String>),
    Image(ImageKey, Result<Image, String>),
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    min_x: f32,
    transform: Option<zomboid_engine::org::lwjgl::util::vector::matrix4f::Matrix4f>,
}

struct GpuImage {
    bind: wgpu::BindGroup,
    tinted: bool,
    frame: [f32; 4],
    size: (u32, u32),
}

/// A file asked for: on its way, unusable, or on the graphics card.
enum Slot<T> {
    Loading,
    Failed,
    Ready(T),
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    clip: [[f32; 4]; 3],
    normal: [[f32; 4]; 3],
    light: [f32; 4],
    tint: [f32; 4],
    direction: [f32; 4],
}

pub struct GroundItems {
    chunks: HashMap<(i32, i32), (u64, Vec<GroundItem>)>,
    meshes: HashMap<String, Slot<GpuMesh>>,
    images: HashMap<ImageKey, Slot<GpuImage>>,
    clothing: HashMap<
        String,
        Option<zomboid_engine::zombie::core::skinnedmodel::population::clothing_item::ClothingItem>,
    >,
    loader: EquipmentAssetLoader,
    colors: Colors,
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<Done>,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    quad: wgpu::Buffer,
    /// without culling, back faces culled, front faces culled
    pipelines: [wgpu::RenderPipeline; 3],
}

/// ItemModelRenderer.initTextureName
fn texture_path(name: &str, suffix: &str) -> String {
    let name = if suffix.is_empty() {
        name
    } else {
        name.strip_suffix(".png").unwrap_or(name)
    };
    if name.contains("media/") || name.contains("media\\") {
        return match suffix {
            "" => name.to_string(),
            _ => format!("{name}{suffix}.png"),
        };
    }
    format!("media/textures/{name}{suffix}.png")
}

fn read_image(root: &Path, name: &str) -> Result<Rgba, String> {
    let path = asset_path(root, name)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (pixels, w, h) = decode_png(&bytes)?;
    if w == 0 || h == 0 {
        return Err(format!("empty texture {name}"));
    }
    Ok(Rgba {
        pixels,
        size: (w, h),
    })
}

/// SmartTexture.addTintedOverlay: the picture darkens what is under it, then goes over it in its colour.
fn tinted_overlay(dst: &mut Rgba, overlay: &Rgba, mask: &Rgba, intensity: f32, color: [f32; 3]) {
    stain(dst, overlay, mask, intensity, true);
    let mut tint = overlay.clone();
    colorize(&mut tint, color.map(|c| (c * 255.0).round() as i32), 0.0);
    blend(dst, &tint, None);
}

/// ItemModelRenderer.checkSmartTexture, and the textures of the packs for an item without a model.
fn load_image(
    root: &Path,
    packs: Option<&PackPageCatalog>,
    key: &ImageKey,
) -> Result<Image, String> {
    match key {
        ImageKey::Icon(name) => {
            if let Some((packs, sprite)) = packs.and_then(|p| Some((p, p.resolve(name)?))) {
                let page = packs.decode(&sprite.page)?;
                let t = &sprite.tile;
                sprite.uv(page.width, page.height)?;
                let mut pixels = Vec::with_capacity((t.w * t.h * 4) as usize);
                for y in t.y..t.y + t.h {
                    let at = (y as usize * page.width as usize + t.x as usize) * 4;
                    pixels.extend_from_slice(&page.rgba[at..at + t.w as usize * 4]);
                }
                return Ok(Image {
                    rgba: Rgba {
                        pixels,
                        size: (t.w as u32, t.h as u32),
                    },
                    tinted: false,
                    frame: [t.off_x, t.off_y, t.orig_w, t.orig_h].map(|v| v as f32),
                });
            }
            let rgba = read_image(root, &texture_path(name, ""))?;
            Ok(Image {
                frame: [0.0, 0.0, rgba.size.0 as f32, rgba.size.1 as f32],
                rgba,
                tinted: false,
            })
        }
        ImageKey::Model {
            name,
            world_static,
            tint,
            blood,
            fluid,
        } => {
            let mut rgba = read_image(root, &texture_path(name, ""))?;
            let mask = |suffix: &str| {
                let name = texture_path(name, suffix);
                (*world_static)
                    .then(|| read_image(root, &name).ok())
                    .flatten()
            };
            let (tint_mask, fluid_mask) = (mask("TINT"), fluid.and_then(|_| mask("FLUIDTINT")));
            let whole = read_image(root, "media/textures/FullAlpha.png");
            if let Some(m) = &tint_mask {
                tinted_overlay(
                    &mut rgba,
                    m,
                    whole.as_ref().map_err(String::clone)?,
                    1.0,
                    tint.map(f32::from_bits),
                );
            }
            let blood = f32::from_bits(*blood);
            if blood > 0.0 {
                let folder = "media/textures/BloodTextures";
                let overlay = read_image(root, &format!("{folder}/BloodOverlayWeapon.png"))?;
                let mask = read_image(root, &format!("{folder}/BloodOverlayWeaponMask.png"))?;
                stain(&mut rgba, &overlay, &mask, blood, true);
            }
            if let (Some(m), Some((level, color))) = (&fluid_mask, fluid) {
                let color = color.map(f32::from_bits);
                tinted_overlay(
                    &mut rgba,
                    m,
                    whole.as_ref().map_err(String::clone)?,
                    f32::from_bits(*level),
                    color,
                );
            }
            Ok(Image {
                rgba,
                tinted: tint_mask.is_some(),
                frame: [0.0; 4],
            })
        }
    }
}

/// The picture of an item: its own texture, else what its script gives (`Item_` + icon).
fn icon_name(
    item: &zomboid_engine::zombie::inventory::inventory_item::InventoryItem,
    script: &zomboid_engine::zombie::scripting::item::Item,
) -> String {
    let of = |key: &str| {
        let last = script.unported.iter().rev().find(|(k, _)| k == key);
        last.map(|(_, v)| v.trim())
    };
    if let Some(t) = &item.texture {
        return t.clone();
    }
    let by_index = usize::try_from(item.model_index)
        .ok()
        .and_then(|i| of("iconsfortexture")?.split(';').nth(i));
    let icon = by_index.or_else(|| of("icon")).unwrap_or("None").trim();
    format!("Item_{icon}")
}

/// The clip rows of a model: `rows` after the camera's angles (`RenderMain`'s rotations) and the item's transform.
fn clip_rows(rows: [[f32; 4]; 3], angle: [f32; 3], transform: &Matrix4f) -> [[f32; 4]; 3] {
    let mut m = Matrix4f::default();
    m.rotate_xyz(0.0, -std::f32::consts::PI, 0.0);
    let [x, y, z] = angle.map(|a| f64::from(a).to_radians() as f32);
    m.rotate_xyz(x, y, z);
    m.mul(transform);
    let columns = [
        [m.m00, m.m01, m.m02, m.m03],
        [m.m10, m.m11, m.m12, m.m13],
        [m.m20, m.m21, m.m22, m.m23],
        [m.m30, m.m31, m.m32, m.m33],
    ];
    rows.map(|r| columns.map(|c| r.iter().zip(c).map(|(a, b)| a * b).sum()))
}

impl GroundItems {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        root: &Path,
        packs: Option<Arc<PackPageCatalog>>,
    ) -> Result<Self, String> {
        let (jobs, todo) = mpsc::channel();
        let (tell, done) = mpsc::channel();
        let folder: PathBuf = root.to_path_buf();
        let loader = EquipmentAssetLoader::new(root, false)?;
        std::thread::Builder::new()
            .name("ground items".into())
            .spawn(move || {
                let loader = EquipmentAssetLoader::new(&folder, false);
                for job in todo {
                    let result = match job {
                        Job::Mesh(name) => {
                            let mesh = match &loader {
                                Ok(l) => l.load_static_mesh(&name),
                                Err(e) => Err(e.clone()),
                            };
                            Done::Mesh(name, mesh)
                        }
                        Job::Image(key) => {
                            let image = load_image(&folder, packs.as_deref(), &key);
                            Done::Image(key, image)
                        }
                    };
                    if tell.send(result).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ground items"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ground_items.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ground items"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ground items"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let vertex_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];
        let instance_attrs = wgpu::vertex_attr_array![
            3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4,
            8 => Float32x4, 9 => Float32x4, 10 => Float32x4, 11 => Float32x4];
        let pipelines = [None, Some(wgpu::Face::Back), Some(wgpu::Face::Front)].map(|cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ground items"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<Vertex>() as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &vertex_attrs,
                        }),
                        Some(wgpu::VertexBufferLayout {
                            array_stride: std::mem::size_of::<Instance>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        }),
                    ],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        // glBlendFuncSeparate(GL_ONE, GL_ONE_MINUS_SRC_ALPHA, ...)
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let quad = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ];
        let quad = quad.map(|[x, y]: [f32; 2]| Vertex {
            position: [x, y, 0.0],
            normal: [0.0; 3],
            uv: [x, y],
        });
        Ok(GroundItems {
            chunks: HashMap::new(),
            meshes: HashMap::new(),
            images: HashMap::new(),
            clothing: HashMap::new(),
            loader,
            colors: Colors::default(),
            jobs,
            done,
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ground items"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            quad: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ground item picture"),
                contents: bytemuck::cast_slice(&quad),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            pipelines,
        })
    }

    /// Reads the chunks that changed since the last frame, and forgets the files no item uses any more.
    fn refresh(&mut self, scene: &Scene) {
        let mut old = std::mem::take(&mut self.chunks);
        let mut changed = false;
        for chunk in scene.state.iter().flat_map(|st| &st.chunks) {
            let key = (chunk.wx, chunk.wy);
            let revision = scene.fbo_chunk_revision(key.0, key.1);
            if let Some(known) = old.remove(&key).filter(|k| k.0 == revision) {
                self.chunks.insert(key, known);
                continue;
            }
            changed = true;
            let items = self.read_chunk(scene, chunk);
            self.chunks.insert(key, (revision, items));
        }
        if !changed && old.is_empty() {
            return;
        }
        let items = || self.chunks.values().flat_map(|(_, items)| items);
        let meshes: HashSet<_> = items()
            .filter_map(|i| Some(i.model.as_ref()?.0.mesh_name.as_str()))
            .collect();
        let images: HashSet<_> = items()
            .flat_map(|i| i.model.iter().map(|m| &m.1).chain([&i.icon]))
            .collect();
        // a file on its way keeps its place: its answer must find it
        self.meshes
            .retain(|k, v| matches!(v, Slot::Loading) || meshes.contains(k.as_str()));
        self.images
            .retain(|k, v| matches!(v, Slot::Loading) || images.contains(k));
    }

    fn read_chunk(
        &mut self,
        scene: &Scene,
        chunk: &zomboid_engine::zombie::iso::iso_chunk::IsoChunk,
    ) -> Vec<GroundItem> {
        let mut out = Vec::new();
        let Some(world) = scene.state.as_ref().map(|st| &st.world) else {
            return out;
        };
        for z in chunk.get_min_level()..=chunk.get_max_level() {
            for i in 0..64 {
                let Some(square) = chunk.get_grid_square(i % 8, i / 8, z) else {
                    continue;
                };
                let first = out.len();
                for object in &square.objects {
                    let w = match object.save.as_ref().map(|s| &s.class) {
                        Some(ClassSave::WorldInventory(w)) => w,
                        // zombie.iso.objects.IsoTrap.render: the device's model in the middle of the square, else its
                        // icon (a placed sprite is the scene's)
                        Some(ClassSave::Trap(t)) => {
                            let Some(item) = &t.item else { continue };
                            let Some(script) = world.scripts.item(&item.full_type) else {
                                continue;
                            };
                            let placed = matches!(script.get("placedSprite"), Some(Value::Str(Some(s))) if !s.is_empty());
                            if placed && !renderer::weapon_has_model(&world.scripts, item, script) {
                                continue;
                            }
                            let (x, y) = (chunk.wx * 8 + i % 8, chunk.wy * 8 + i / 8);
                            let on_carpet = square.properties.property_equals(
                                &world.alias,
                                "FootstepMaterial",
                                "Carpet",
                            );
                            let position = [x as f32 + 0.5, y as f32 + 0.5, z as f32];
                            out.push(self.ground_item(
                                world,
                                item,
                                script,
                                None,
                                position,
                                (x, y, z),
                                0.0,
                                on_carpet,
                            ));
                            continue;
                        }
                        // zombie.iso.objects.IsoCarBatteryCharger.renderAnimatedAttachments: the charger in the middle
                        // of the square and its battery beside it, each with a turn of its own
                        Some(ClassSave::Charger(c)) => {
                            let (x, y) = (chunk.wx * 8 + i % 8, chunk.wy * 8 + i / 8);
                            let on_carpet = square.properties.property_equals(
                                &world.alias,
                                "FootstepMaterial",
                                "Carpet",
                            );
                            for (part, at, turn) in
                                [(&c.item, 0.5, 315.0), (&c.battery, 0.75, 90.0)]
                            {
                                let Some(part) = part else { continue };
                                let mut item = part.item.clone();
                                item.world_z_rotation = turn;
                                let Some(script) = world.scripts.item(&item.full_type) else {
                                    continue;
                                };
                                let position = [x as f32 + at, y as f32 + at, z as f32];
                                out.push(self.ground_item(
                                    world,
                                    &item,
                                    script,
                                    None,
                                    position,
                                    (x, y, z),
                                    0.0,
                                    on_carpet,
                                ));
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    let Some(item) = &w.item else { continue };
                    let Some(script) = world.scripts.item(&item.full_type) else {
                        continue;
                    };
                    if !matches!(script.get("worldRender"), Some(Value::Bool(true))) {
                        continue;
                    }
                    let of_object = object.save.as_ref().map(|s| &s.components);
                    let on_carpet = square.properties.property_equals(
                        &world.alias,
                        "FootstepMaterial",
                        "Carpet",
                    );
                    let (x, y) = (chunk.wx * 8 + i % 8, chunk.wy * 8 + i / 8);
                    let position = [x as f32 + w.xoff, y as f32 + w.yoff, z as f32 + w.zoff];
                    out.push(self.ground_item(
                        world,
                        item,
                        script,
                        of_object,
                        position,
                        (x, y, z),
                        w.zoff,
                        on_carpet,
                    ));
                }
                // FBORenderCell.renderWorldInventoryObjects
                let distance = |i: &GroundItem| {
                    let d = |n: usize, s: i32| i.position[n] - s as f32;
                    d(0, i.square.0).powi(2) + d(1, i.square.1).powi(2)
                };
                out[first..].sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            }
        }
        out
    }

    /// ItemModelRenderer's choice of model and picture for one item.
    #[allow(clippy::too_many_arguments)]
    fn ground_item(
        &mut self,
        world: &IsoWorld,
        item: &InventoryItem,
        script: &Item,
        of_object: Option<&Vec<(i16, Vec<u8>)>>,
        position: [f32; 3],
        square: (i32, i32, i32),
        zoff: f32,
        on_carpet: bool,
    ) -> GroundItem {
        let clothing = match script.get("clothingItem") {
            Some(Value::Str(Some(name))) => {
                let loader = &self.loader;
                let known = self.clothing.entry(name.clone()).or_insert_with(|| {
                    loader
                        .load_clothing_item(name)
                        .map_err(|e| log::warn!("ground item {name}: {e}"))
                        .ok()
                });
                known.as_ref()
            }
            _ => None,
        };
        // item.getFluidContainer(), else the one the object on the ground took over
        let fluid = item
            .components
            .iter()
            .chain(of_object)
            .find_map(|c| renderer::fluid_look(&world.scripts, &self.colors, c));
        let model = renderer::choose(&world.scripts, item, script, clothing, fluid);
        GroundItem {
            position,
            square,
            zoff,
            on_carpet,
            model: model.map(|m| {
                let key = ImageKey::Model {
                    name: m.texture_name.clone(),
                    world_static: m.world_static,
                    tint: m.tint.map(f32::to_bits),
                    blood: m.blood_level.to_bits(),
                    fluid: (m.fluid.filter(|f| f.filled_ratio > 0.0))
                        .map(|f| (f.filled_ratio.to_bits(), f.color.map(f32::to_bits))),
                };
                (m, key)
            }),
            icon: ImageKey::Icon(icon_name(item, script)),
            icon_scale: match script.get("scaleWorldIcon") {
                Some(Value::F32(s)) => *s,
                _ => 1.0,
            },
            icon_tint: [item.col[0], item.col[1], item.col[2]],
        }
    }

    /// Takes what the loading thread finished.
    fn receive(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        for done in self.done.try_iter() {
            match done {
                Done::Mesh(name, mesh) => {
                    let mesh = mesh.and_then(|mesh| {
                        let elements: Vec<u32> = mesh.elements.iter().map(|&e| e as u32).collect();
                        let vertices = vertex_data(&mesh.vertices)?;
                        if elements.iter().any(|&e| e as usize >= vertices.len()) {
                            return Err("a face names a vertex the mesh does not have".to_string());
                        }
                        let buffer = |contents, usage| {
                            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("ground item"),
                                contents,
                                usage,
                            })
                        };
                        let vertices = bytemuck::cast_slice(&vertices);
                        Ok(GpuMesh {
                            vertices: buffer(vertices, wgpu::BufferUsages::VERTEX),
                            indices: buffer(
                                bytemuck::cast_slice(&elements),
                                wgpu::BufferUsages::INDEX,
                            ),
                            count: elements.len() as u32,
                            min_x: mesh.min_x,
                            transform: mesh.transform,
                        })
                    });
                    let slot = mesh.map_or_else(
                        |e| {
                            log::warn!("ground item model {name}: {e}");
                            Slot::Failed
                        },
                        Slot::Ready,
                    );
                    self.meshes.insert(name, slot);
                }
                Done::Image(key, image) => {
                    let slot = match image {
                        Err(e) => {
                            log::warn!("ground item texture: {e}");
                            Slot::Failed
                        }
                        Ok(image) => {
                            let (width, height) = image.rgba.size;
                            let texture = device.create_texture_with_data(
                                queue,
                                &wgpu::TextureDescriptor {
                                    label: Some("ground item"),
                                    size: wgpu::Extent3d {
                                        width,
                                        height,
                                        depth_or_array_layers: 1,
                                    },
                                    mip_level_count: 1,
                                    sample_count: 1,
                                    dimension: wgpu::TextureDimension::D2,
                                    format: wgpu::TextureFormat::Rgba8Unorm,
                                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                                    view_formats: &[],
                                },
                                wgpu::util::TextureDataOrder::LayerMajor,
                                &image.rgba.pixels,
                            );
                            let view = texture.create_view(&Default::default());
                            Slot::Ready(GpuImage {
                                bind: device.create_bind_group(&wgpu::BindGroupDescriptor {
                                    label: Some("ground item"),
                                    layout: &self.layout,
                                    entries: &[
                                        wgpu::BindGroupEntry {
                                            binding: 0,
                                            resource: wgpu::BindingResource::TextureView(&view),
                                        },
                                        wgpu::BindGroupEntry {
                                            binding: 1,
                                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                                        },
                                    ],
                                }),
                                tinted: image.tinted,
                                frame: image.frame,
                                size: image.rgba.size,
                            })
                        }
                    };
                    self.images.insert(key, slot);
                }
            }
        }
    }

    /// `visible`: whether a point of the world is on the screen and its level is drawn.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        view: &GroundView,
        visible: impl Fn([f32; 3]) -> bool,
    ) -> Result<(), String> {
        self.receive(device, queue);
        self.refresh(view.scene);
        let lights = view.cutaway.light_map();
        let frame = view.cutaway.frame();
        // the item of the 3D placement cursor and the foraging finds, drawn with the items on the ground
        let cursor = view.cursor_items.iter().filter_map(|c| {
            let world = &view.scene.state.as_ref()?.world;
            let script = world.scripts.item(&c.item.full_type)?;
            let [x, y, z] = c.at;
            let square = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
            let zoff = z - square.2 as f32;
            Some(self.ground_item(world, &c.item, script, None, c.at, square, zoff, false))
        });
        let cursor: Vec<GroundItem> = cursor.collect();
        let mut instances = Vec::new();
        let mut missing = Vec::new();
        // (pipeline, mesh or None for the picture, image)
        let mut calls: Vec<(usize, Option<&GpuMesh>, &wgpu::BindGroup)> = Vec::new();
        for item in self
            .chunks
            .values()
            .flat_map(|(_, items)| items)
            .chain(&cursor)
        {
            if frame.hidden.contains(&item.square) || !visible(item.position) {
                continue;
            }
            let (x, y, z) = item.square;
            let square_light = lights.as_ref().and_then(|l| l.get(&item.square));
            let light = square_light.map_or([view.ambient; 3], |l| {
                let verts = std::array::from_fn(|i| l.verts[i] as i32);
                let [px, py, _] = item.position;
                let c = interpolate_light(&verts, px % 1.0, py % 1.0);
                [c.r, c.g, c.b]
            });
            let alpha = view.scene.state.as_ref().map_or(1.0, |st| {
                st.get_grid_square(x, y, z).map_or(1.0, |square| {
                    let sprites = &st.world.sprites;
                    renderer::get_surface_alpha(square, sprites, &st.world.alias, item.zoff, |i| {
                        let key = (x, y, z, i as u32);
                        frame.alphas.get(&key).copied().unwrap_or(1.0)
                    })
                })
            });
            if alpha <= 0.0 {
                continue;
            }
            if let Some((model, key)) = &item.model {
                if !self.meshes.contains_key(&model.mesh_name) {
                    missing.push(Job::Mesh(model.mesh_name.clone()));
                }
                if !self.images.contains_key(key) {
                    missing.push(Job::Image(key.clone()));
                }
            }
            let camera = |position: [f32; 3]| {
                model_view_rows(CharacterView {
                    position,
                    rendered_angle: 0.0,
                    camera_center: view.camera,
                    zoom: view.zoom,
                    viewport: view.size,
                    alpha: 1.0,
                    ambient: view.ambient,
                    lights: None,
                    square_depth: Some(square_depth(view.center, position)),
                    ui_camera: None,
                })
            };
            let light = [light[0], light[1], light[2], alpha];
            let model = item.model.as_ref().map(|(model, key)| {
                (
                    model,
                    self.meshes.get(&model.mesh_name),
                    self.images.get(key),
                )
            });
            if let Some((model, Some(Slot::Ready(mesh)), Some(Slot::Ready(image)))) = model {
                let transform = model.transform(mesh.min_x, mesh.transform.as_ref());
                let [px, py, pz] = item.position;
                let rows = camera([px, py, renderer::adjusted_z(pz, item.on_carpet)])?;
                let [r, g, b] = if image.tinted { [1.0; 3] } else { model.tint };
                let [dx, dy, dz] = model.light_direction();
                let t = &transform;
                instances.push(Instance {
                    clip: clip_rows(rows, model.angle, t),
                    normal: [
                        [t.m00, t.m10, t.m20, 0.0],
                        [t.m01, t.m11, t.m21, 0.0],
                        [t.m02, t.m12, t.m22, 0.0],
                    ],
                    light,
                    tint: [r, g, b, model.hue],
                    direction: [dx, dy, dz, 0.0],
                });
                let pipeline = match model.cull_face {
                    1029 => 1,
                    1028 => 2,
                    _ => 0,
                };
                calls.push((pipeline, Some(mesh), &image.bind));
                continue;
            }
            // Loading: nothing yet; NoModel and Failed: the picture
            let failed = model.is_none_or(|(_, mesh, image)| {
                matches!(mesh, Some(Slot::Failed)) || matches!(image, Some(Slot::Failed))
            });
            if !failed {
                continue;
            }
            match self.images.get(&item.icon) {
                Some(Slot::Ready(image)) => {
                    let [px, py, pz] = item.position;
                    let info = square_light.map_or([view.ambient; 3], |l| l.light_info);
                    let [ox, oy, ow, oh] = image.frame;
                    // the screen point of a square's corner, less `dx` and `dy` of IsoWorldInventoryObject.render
                    let level = z as f32;
                    let mut at = iso(px, py, z);
                    at[1] -= (pz - level) * zomboid_scene::scene::LEVEL_PX as f32;
                    let s = item.icon_scale;
                    let left = at[0] - ow * s / 2.0 + ox * s;
                    let top = at[1] - oh * s * 3.0 / 4.0 + oy * s;
                    let (w, h) = (image.size.0 as f32 * s, image.size.1 as f32 * s);
                    let sx = 2.0 * view.zoom / view.size.0 as f32;
                    let sy = 2.0 * view.zoom / view.size.1 as f32;
                    let tint = item.icon_tint;
                    instances.push(Instance {
                        clip: [
                            [w * sx, 0.0, 0.0, (left - view.camera[0]) * sx],
                            [0.0, -h * sy, 0.0, (view.camera[1] - top) * sy],
                            [0.0, 0.0, 0.0, square_depth(view.center, item.position)],
                        ],
                        normal: [[0.0; 4]; 3],
                        light: [info[0], info[1], info[2], alpha],
                        tint: [tint[0], tint[1], tint[2], 0.0],
                        direction: [0.0, 0.0, 0.0, 1.0],
                    });
                    calls.push((0, None, &image.bind));
                }
                Some(_) => {}
                None => missing.push(Job::Image(item.icon.clone())),
            }
        }
        if !instances.is_empty() {
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ground items"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ground items"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_vertex_buffer(1, buffer.slice(..));
            for (n, (pipeline, mesh, image)) in calls.into_iter().enumerate() {
                let n = n as u32;
                pass.set_pipeline(&self.pipelines[pipeline]);
                pass.set_bind_group(0, image, &[]);
                if let Some(mesh) = mesh {
                    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                    pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.count, 0, n..n + 1);
                } else {
                    pass.set_vertex_buffer(0, self.quad.slice(..));
                    pass.draw(0..6, n..n + 1);
                }
            }
        }
        for job in missing {
            let new = match &job {
                Job::Mesh(name) => self.meshes.insert(name.clone(), Slot::Loading).is_none(),
                Job::Image(key) => self.images.insert(key.clone(), Slot::Loading).is_none(),
            };
            // the thread ends only with this side
            if new {
                let _ = self.jobs.send(job);
            }
        }
        let loading = (self.meshes.values().filter(|s| matches!(s, Slot::Loading))).count()
            + (self.images.values().filter(|s| matches!(s, Slot::Loading))).count();
        zomboid_engine::perf::waiting("item models and pictures", loading);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_names_follow_init_texture_name() {
        assert_eq!(texture_path("Bag", ""), "media/textures/Bag.png");
        assert_eq!(
            texture_path("Bag.png", "TINT"),
            "media/textures/BagTINT.png"
        );
        assert_eq!(texture_path("media/a/Bag.png", ""), "media/a/Bag.png");
        assert_eq!(texture_path("media/a/Bag", "TINT"), "media/a/BagTINT.png");
    }

    /// An item turned about the vertical axis keeps its height on the screen and its origin.
    #[test]
    fn the_world_rotation_keeps_the_origin() {
        let rows = [
            [1.0, 0.0, 0.5, 0.25],
            [0.0, 1.0, 0.5, -0.5],
            [0.1, 0.2, 0.3, 0.4],
        ];
        let clip = clip_rows(rows, [0.0, 90.0, 0.0], &Matrix4f::default());
        for (row, was) in clip.iter().zip(rows) {
            assert!((row[3] - was[3]).abs() < 1e-6);
            assert!((row[1] - was[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn the_shader_compiles() {
        let source = include_str!("ground_items.wgsl");
        wgpu::naga::front::wgsl::parse_str(source).unwrap();
    }
}
