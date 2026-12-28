//! The vehicles of the scene: zombie.core.skinnedmodel.model.Model.DrawVehicle on the game's own meshes, textures and
//! masks, and their shadows (zombie.iso.fboRenderChunk.FBORenderShadows).
//!
//! NOT PORTED: the reflections of the sky box (the `_noreflect` shaders are followed), the animation of the two models
//! that are not static, the shadow's slope on stairs and ramps.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use wgpu::util::DeviceExt;
use zomboid_engine::native::assimp;
use zomboid_engine::zombie::core::skinnedmodel::model::jassimp::processed_ai_scene::{
    ProcessedAiScene, ProcessedAiSceneParams,
};
use zomboid_engine::zombie::core::skinnedmodel::model::jassimp::LoadMode;
use zomboid_engine::zombie::core::skinnedmodel::model::model_instance::interpolate_light;
use zomboid_engine::zombie::core::skinnedmodel::model::model_loader::load_txt;
use zomboid_engine::zombie::core::skinnedmodel::model::vertex_buffer_object::VertexType;
use zomboid_engine::zombie::core::skinnedmodel::shader::shader::set_light;
use zomboid_engine::zombie::lua::vehicles::draw::{ModelDraw, VehicleDraw};
use zomboid_engine::zombie::scripting::objects::vehicle_script::Skin;
use zomboid_scene::cutaway_view::LightMap;

use crate::character_renderer::equipment_visual::{asset_path, mesh_path};
use crate::character_renderer::{anchor_world_pixels, camera_rotation, core_scale, rotate_y};
use crate::world_depth::square_depth;

/// What the frame's camera gives every vehicle.
#[derive(Clone, Copy)]
pub struct VehicleView<'a> {
    pub camera_center: [f32; 2],
    pub zoom: f32,
    pub viewport: (u32, u32),
    /// `IsoCamera.frameState.camCharacterX, camCharacterY`
    pub player: [f32; 2],
    /// The squares' lights. None: the scene draws without them, and `flat` is the light.
    pub lights: Option<&'a LightMap>,
    pub flat: f32,
    /// Whether a square is in a room
    pub in_room: &'a dyn Fn(i32, i32, i32) -> bool,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    clip: [[f32; 4]; 3],
    ambient: [f32; 4],
    light_dir: [[f32; 4]; 5],
    light_col: [[f32; 4]; 5],
    paint: [f32; 4],
    params: [f32; 4],
    zone_a: [[f32; 4]; 27],
    zone_b: [[f32; 4]; 27],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    uv2: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ShadowVertex {
    position: [f32; 3],
    uv: [f32; 2],
    alpha: f32,
}

/// The rows of a 3x4 matrix
type Rows = [[f32; 4]; 3];

struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    /// `ModelMesh.transform`
    transform: Rows,
}

/// The eight textures of a vehicle's skin, or a wheel's own as the first
type TextureKey = [Option<String>; 8];

struct Alpha {
    now: f32,
    /// The frame that drew the vehicle last
    frame: u64,
    /// what `lights` gave last
    lights: Option<VehicleLights>,
}

/// The ambient colour, and the directions and colours of the square's lights
type VehicleLights = ([f32; 4], [[f32; 4]; 5], [[f32; 4]; 5]);

struct Draw {
    mesh: Arc<Mesh>,
    textures: Arc<wgpu::BindGroup>,
}

pub struct VehicleRenderer {
    root: PathBuf,
    files: Files,
    uniforms: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,
    uniform_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    models: wgpu::RenderPipeline,
    shadows: wgpu::RenderPipeline,
    shadow_vertices: Option<wgpu::Buffer>,
    /// None: a file the game does not have, or one that failed (said once)
    meshes: HashMap<String, Option<Arc<Mesh>>>,
    textures: HashMap<String, Option<wgpu::TextureView>>,
    binds: HashMap<TextureKey, Arc<wgpu::BindGroup>>,
    alphas: HashMap<i16, Alpha>,
    frame: u64,
    at: Option<Instant>,
}

/// The uniforms' place for a model in the buffer (`min_uniform_buffer_offset_alignment` is at most 256)
const STRIDE: u64 = (size_of::<Uniform>() as u64).next_multiple_of(256);

/// Core.DoPushIsoStuff for a vehicle and `S(-1, 1, 1) R_y(PI)`
fn vehicle_direction(p: [f32; 3]) -> [f32; 3] {
    let r = rotate_y(p, std::f32::consts::PI);
    camera_rotation([-r[0], r[1], r[2]])
}

/// `renderTransform` times the mesh's transform: ModelInstanceRenderData.postMultiplyMeshTransform
fn model_rows(m: &ModelDraw, mesh: &Rows) -> Rows {
    let t = &m.transform;
    let r = [
        [t.m00, t.m10, t.m20, t.m30],
        [t.m01, t.m11, t.m21, t.m31],
        [t.m02, t.m12, t.m22, t.m32],
    ];
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            let own = if j == 3 { r[i][3] } else { 0.0 };
            r[i][0] * mesh[0][j] + r[i][1] * mesh[1][j] + r[i][2] * mesh[2][j] + own
        })
    })
}

/// The rows that take a point of the mesh to the clip space
fn clip_rows(v: &VehicleDraw, rows: &Rows, view: &VehicleView) -> Rows {
    // ModelSlotRenderData: `centerOfMassMagic`, and the 0.72 that every model of this client leaves out
    let mass = v.height - 0.7 - v.at[2] * 3.0 * 0.816_496_7 + 0.72;
    let scale = core_scale();
    let px = 1920.0 * scale;
    let sx = 2.0 * view.zoom / view.viewport.0 as f32;
    let sy = 2.0 * view.zoom / view.viewport.1 as f32;
    // Ortho near -10, far 10
    let depth = -scale / 20.0;
    let anchor = anchor_world_pixels(v.at);
    let up = vehicle_direction([0.0, mass, 0.0]);
    let col: [[f32; 3]; 4] =
        std::array::from_fn(|j| vehicle_direction([rows[0][j], rows[1][j], rows[2][j]]));
    let own = square_depth(view.player, [v.at[0], v.at[1], v.height / 2.44949]);
    let mut out = [[0.0; 4]; 3];
    for (j, c) in col.iter().enumerate() {
        out[0][j] = c[0] * px * sx;
        out[1][j] = c[1] * px * sy;
        out[2][j] = c[2] * depth;
    }
    out[0][3] += (anchor[0] - view.camera_center[0] + up[0] * px) * sx;
    out[1][3] += (view.camera_center[1] - anchor[1] + up[1] * px) * sy;
    out[2][3] += own;
    out
}

/// The zones' flags by zone: the original sends the sixteen of a matrix transposed.
fn zones(v: &VehicleDraw) -> ([[f32; 4]; 27], [[f32; 4]; 27]) {
    let o = &v.overlays;
    let of = |z: &[[f32; 16]; 2], k: usize| z[k / 16][k % 16 % 4 * 4 + k % 16 / 4];
    let a = |k| {
        [
            of(&o.uninstall, k),
            of(&o.lights, k),
            of(&o.damage1, k),
            of(&o.damage2, k),
        ]
    };
    let b = |k| [of(&o.blood1, k), of(&o.blood2, k), 0.0, 0.0];
    (std::array::from_fn(a), std::array::from_fn(b))
}

/// The lit, ambient part: BaseVehicle.updateLights and ModelSlotRenderData.init's local lights.
/// `last`: its light a frame ago. The light map comes from another thread: the square a fast car has just reached can be
/// missing in it, or not looked at yet, for some frames; the car the player sits in keeps its light until it is there.
fn lights(v: &VehicleDraw, view: &VehicleView, last: Option<VehicleLights>) -> VehicleLights {
    let mut dir = [[0.0, 1.0, 0.0, 0.0]; 5];
    let mut col = [[0.0; 4]; 5];
    let Some(map) = view.lights else {
        return ([view.flat; 4], dir, col);
    };
    let [x, y, z] = v.at;
    let (sx, sy) = (x.floor(), y.floor());
    let square = map.get(&(sx as i32, sy as i32, z.floor() as i32));
    if let Some(last) = last.filter(|_| v.force_seen && square.is_none_or(|l| l.vis & 1 == 0)) {
        return last;
    }
    let Some(l) = square else {
        return ([0.0; 4], dir, col);
    };
    let verts = [l.verts[0], l.verts[1], l.verts[2], l.verts[3]].map(|c| c as i32);
    let c = interpolate_light(&verts, x - sx, y - sy);
    // the fifth light's colour is not in what the library gives
    if v.force_seen || l.vis & 1 != 0 {
        for (i, r) in l.lights.iter().enumerate() {
            let [lx, ly, lz] = v.local_pos(r.x as f32, r.y as f32);
            let (r1, g1, b1, rad) = (r.r, r.g, r.b, r.radius as f32);
            let (d, c) = set_light(lx, ly, lz, r1, g1, b1, rad, f32::NAN, [0.0; 3]);
            dir[i] = [d[0], d[1], d[2], 0.0];
            col[i] = [c[0], c[1], c[2], 0.0];
        }
    }
    ([c.r, c.g, c.b, 0.0], dir, col)
}

/// The shader of a model script, as `params.x` names it. None: one that no vehicle of the game has.
fn shader_kind(shader: Option<&str>) -> Option<f32> {
    Some(match shader? {
        "vehiclewheel" => 0.0,
        "vehicle" | "vehicle_noreflect" => 1.0,
        "vehicle_multiuv" | "vehicle_multiuv_noreflect" => 2.0,
        "vehicle_norandom_multiuv" | "vehicle_norandom_multiuv_noreflect" => 3.0,
        _ => return None,
    })
}

fn load_mesh(root: &Path, name: &str) -> Result<(Vec<Vertex>, Vec<u32>, Rows), String> {
    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let (array, elements, transform) = match mesh_path(root, name) {
        Ok((path, selection)) => {
            let imported = assimp::import_file(&path.to_string_lossy(), &read(&path)?, "mesh")?;
            let mut params = ProcessedAiSceneParams::create(&imported);
            params.mode = LoadMode::StaticMesh;
            params.mesh_name = selection;
            let mesh = ProcessedAiScene::process(&params)?;
            let mesh = mesh.static_meshes.into_iter().next();
            let mesh = mesh.ok_or_else(|| format!("no mesh in {name}"))?;
            (mesh.vertices_unskinned, mesh.elements, mesh.transform)
        }
        // FileTask_AbstractLoadModel.checkExtensionType: last of all `media/models/<name>.txt`, the wheel's
        Err(missing) => {
            let path =
                asset_path(root, &format!("media/models/{name}.txt")).map_err(|_| missing)?;
            let text = String::from_utf8_lossy(&read(&path)?).into_owned();
            let mesh = load_txt(&text, true, false, None)?;
            let none = || format!("no mesh in {name}");
            let array = mesh.vertices.ok_or_else(none)?;
            (array, mesh.elements.ok_or_else(none)?, None)
        }
    };
    let all = &array.format.elements;
    let find = |kind| (0..all.len()).filter(move |&i| all[i].element_type == Some(kind));
    let need = |kind| find(kind).next().ok_or(format!("{name}: no {kind:?}"));
    let p = need(VertexType::VertexArray)?;
    let n = need(VertexType::NormalArray)?;
    let mut uvs = find(VertexType::TextureCoordArray);
    let (uv, uv2) = (uvs.next(), uvs.next());
    let read =
        |i, e: Option<usize>, k: usize| e.map_or(0.0, |e| array.get_element_float(i, e, k as i32));
    let vertices = (0..array.num_vertices)
        .map(|i| Vertex {
            position: std::array::from_fn(|k| read(i, Some(p), k)),
            normal: std::array::from_fn(|k| read(i, Some(n), k)),
            uv: std::array::from_fn(|k| read(i, uv, k)),
            uv2: std::array::from_fn(|k| read(i, uv2, k)),
        })
        .collect::<Vec<_>>();
    let indices: Vec<u32> = elements.iter().map(|&i| i as u32).collect();
    if indices.iter().any(|&i| i as usize >= vertices.len()) {
        return Err(format!("{name}: an index past the vertices"));
    }
    // the importer keeps the node's rows in the columns, and postMultiplyMeshTransform transposes them
    let transform = transform.map_or(
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
        |m| {
            [
                [m.m00, m.m01, m.m02, m.m03],
                [m.m10, m.m11, m.m12, m.m13],
                [m.m20, m.m21, m.m22, m.m23],
            ]
        },
    );
    Ok((vertices, indices, transform))
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba: &[u8],
    (width, height): (u32, u32),
) -> wgpu::TextureView {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("vehicle texture"),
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
        rgba,
    );
    texture.create_view(&Default::default())
}

fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    shader: &wgpu::ShaderModule,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    entries: [&str; 2],
    vertex: (u64, &[wgpu::VertexAttribute]),
    model: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("vehicle pipeline layout"),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entries[1]),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(entries[0]),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: vertex.0,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: vertex.1,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entries[1]),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // glCullFace(GL_FRONT) with GL's counter-clockwise front
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: model.then_some(wgpu::Face::Front),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(model),
            depth_compare: Some(if model {
                wgpu::CompareFunction::Less
            } else {
                wgpu::CompareFunction::LessEqual
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// What a file of `media` became on its thread
enum Loaded {
    Mesh(Result<(Vec<Vertex>, Vec<u32>, Rows), String>),
    Texture(Result<(Vec<u8>, u32, u32), String>),
}

/// Threads that read the models and textures of the vehicles before they are on the screen.
struct Files {
    orders: Sender<(bool, String)>,
    done: Receiver<(String, Loaded)>,
    /// Ordered and not here yet
    pending: HashSet<String>,
    /// The vehicles whose files were ordered
    seen: HashSet<i16>,
}

const FILE_THREADS: usize = 2;
/// Files sent to the card in a frame; a texture of 1024 pixels takes under a millisecond.
const FILES_PER_FRAME: usize = 2;

impl Files {
    fn new(root: &Path) -> Self {
        let (orders, jobs) = channel::<(bool, String)>();
        let jobs = Arc::new(Mutex::new(jobs));
        let (tx, done) = channel();
        for _ in 0..FILE_THREADS {
            let (root, jobs, tx) = (root.to_path_buf(), jobs.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                let Ok((mesh, name)) = job else { break };
                let _t = zomboid_engine::perf::span("vehicle files load");
                let loaded = if mesh {
                    Loaded::Mesh(load_mesh(&root, &name))
                } else {
                    Loaded::Texture(read_texture(&root, &name))
                };
                if tx.send((name, loaded)).is_err() {
                    break;
                }
            });
        }
        Files {
            orders,
            done,
            pending: HashSet::new(),
            seen: HashSet::new(),
        }
    }
}

/// Reads a texture of `media/textures`
fn read_texture(root: &Path, name: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let path = match name.strip_prefix("media/") {
        Some(_) => asset_path(root, name)?,
        None => asset_path(root, &format!("media/textures/{name}.png"))?,
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    zomboid_content::atlas::decode_png(&bytes)
}

/// BaseVehicle.getShadowTexture
fn shadow_texture(v: &VehicleDraw) -> &str {
    (v.skin.texture_shadow.as_deref()).unwrap_or("media/vehicleShadow.png")
}

impl VehicleRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, root: &Path) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vehicle uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        }];
        entries.extend((1..=8).map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }));
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vehicle textures"),
            entries: &entries,
        });
        // TextureID: linear, repeated
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("vehicle sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("vehicle.wgsl"));
        let model = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2];
        let quad = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32];
        let layouts = [Some(&uniform_layout), Some(&texture_layout)];
        let models = pipeline(
            device,
            format,
            &shader,
            &layouts,
            ["vs_main", "fs_main"],
            (size_of::<Vertex>() as u64, &model),
            true,
        );
        let shadows = pipeline(
            device,
            format,
            &shader,
            &layouts,
            ["vs_shadow", "fs_shadow"],
            (size_of::<ShadowVertex>() as u64, &quad),
            false,
        );
        let (uniforms, uniform_bind) = Self::uniform_buffer(device, &uniform_layout, 16);
        Self {
            root: root.into(),
            files: Files::new(root),
            uniforms,
            uniform_bind,
            uniform_layout,
            texture_layout,
            sampler,
            models,
            shadows,
            shadow_vertices: None,
            meshes: HashMap::new(),
            textures: HashMap::new(),
            binds: HashMap::new(),
            alphas: HashMap::new(),
            frame: 0,
            at: None,
        }
    }

    fn uniform_buffer(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        count: u64,
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vehicle uniforms"),
            size: count * STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vehicle uniforms"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<Uniform>() as u64),
                }),
            }],
        });
        (buffer, bind)
    }

    /// The model's mesh, read now if no thread did
    fn mesh(&mut self, device: &wgpu::Device, name: &str) -> Option<Arc<Mesh>> {
        if let Some(m) = self.meshes.get(name) {
            return m.clone();
        }
        let loaded = load_mesh(&self.root, name);
        self.keep_mesh(device, name, loaded)
    }

    fn keep_mesh(
        &mut self,
        device: &wgpu::Device,
        name: &str,
        loaded: Result<(Vec<Vertex>, Vec<u32>, Rows), String>,
    ) -> Option<Arc<Mesh>> {
        let loaded = loaded.inspect_err(|e| log::error!("vehicle mesh: {e}"));
        let mesh = loaded.ok().map(|(vertices, indices, transform)| {
            let buffer = |contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("vehicle mesh"),
                    contents,
                    usage,
                })
            };
            Arc::new(Mesh {
                vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
                indices: buffer(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
                count: indices.len() as u32,
                transform,
            })
        });
        self.meshes.insert(name.into(), mesh.clone());
        mesh
    }

    /// The texture, read now if no thread did; whether there is one
    fn load_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, name: &str) -> bool {
        if let Some(t) = self.textures.get(name) {
            return t.is_some();
        }
        let loaded = read_texture(&self.root, name);
        self.keep_texture(device, queue, name, loaded)
    }

    fn keep_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        loaded: Result<(Vec<u8>, u32, u32), String>,
    ) -> bool {
        let view = loaded
            .inspect_err(|e| log::error!("vehicle texture {name}: {e}"))
            .ok()
            .map(|(rgba, w, h)| upload(device, queue, &rgba, (w, h)));
        let found = view.is_some();
        self.textures.insert(name.into(), view);
        found
    }

    /// Takes the files that arrived, a few in a frame
    fn take_files(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        for _ in 0..FILES_PER_FRAME {
            let Ok((name, loaded)) = self.files.done.try_recv() else {
                break;
            };
            self.files.pending.remove(&name);
            match loaded {
                Loaded::Mesh(m) if !self.meshes.contains_key(&name) => {
                    self.keep_mesh(device, &name, m);
                }
                Loaded::Texture(t) if !self.textures.contains_key(&name) => {
                    self.keep_texture(device, queue, &name, t);
                }
                _ => {}
            }
        }
    }

    /// Orders what is missing of the vehicle; whether all of it is here
    fn ready(&mut self, v: &VehicleDraw) -> bool {
        let mut names = vec![(false, shadow_texture(v).to_owned())];
        for m in &v.models {
            let Some(kind) = shader_kind(m.model.shader_name.as_deref()) else {
                continue;
            };
            names.extend(m.model.mesh_name.clone().map(|n| (true, n)));
            let key = textures(&v.skin, m.model.texture_name.as_ref(), kind);
            names.extend(key.into_iter().flatten().map(|n| (false, n)));
        }
        let mut ready = true;
        for (mesh, name) in names {
            let here = if mesh {
                self.meshes.contains_key(&name)
            } else {
                self.textures.contains_key(&name)
            };
            if here {
                continue;
            }
            // (without its threads the file is read where it is drawn)
            if self.files.pending.contains(&name)
                || self.files.orders.send((mesh, name.clone())).is_ok()
            {
                self.files.pending.insert(name);
                ready = false;
            }
        }
        ready
    }

    fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: TextureKey,
    ) -> Arc<wgpu::BindGroup> {
        if let Some(b) = self.binds.get(&key) {
            return b.clone();
        }
        for name in key.iter().flatten() {
            self.load_texture(device, queue, name);
        }
        // nothing is bound for a missing texture: it reads as transparent black
        let none = upload(device, queue, &[0; 4], (1, 1));
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Sampler(&self.sampler),
        }];
        entries.extend(key.iter().zip(1..).map(|(name, binding)| {
            let view = name.as_ref().and_then(|n| self.textures.get(n)?.as_ref());
            wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view.unwrap_or(&none)),
            }
        }));
        let bind = Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vehicle textures"),
            layout: &self.texture_layout,
            entries: &entries,
        }));
        self.binds.insert(key, bind.clone());
        bind
    }

    /// IsoObject.updateAlpha towards what the player sees of it; None: its square was never seen, it is not drawn
    fn alpha(&mut self, v: &VehicleDraw, view: &VehicleView, multiplier: f32) -> Option<f32> {
        let under = |x: i32, y: i32| (x, y, v.at[2].floor() as i32);
        let vis = |at| view.lights.map_or(7, |m| m.get(&at).map_or(0, |l| l.vis));
        let here = under(v.at[0].floor() as i32, v.at[1].floor() as i32);
        if !v.force_seen && vis(here) & 1 == 0 {
            return None;
        }
        // couldSeeIntersectedSquare
        let could_see = v.squares.iter().any(|&[x, y]| vis(under(x, y)) & 4 != 0);
        let target = f32::from(u8::from(v.force_seen || could_see));
        let a = self.alphas.entry(v.id).or_insert(Alpha {
            now: 0.0,
            frame: 0,
            lights: None,
        });
        a.frame = self.frame;
        let shown = a.now;
        let step = multiplier * 0.28;
        let mul = if (view.in_room)(here.0, here.1, here.2) {
            0.5
        } else {
            0.25
        };
        if a.now < target {
            a.now = (a.now + step * mul).min(target);
        } else if a.now > target {
            a.now = (a.now - step / 14.0).max(target);
        }
        Some(shown)
    }

    fn shadow(v: &VehicleDraw, view: &VehicleView, alpha: f32) -> Option<[ShadowVertex; 4]> {
        let [x, y, z] = v.at;
        let light = match view.lights {
            None => view.flat,
            Some(map) => {
                let l = map.get(&(x.floor() as i32, y.floor() as i32, z.floor() as i32))?;
                if l.vis & 1 == 0 {
                    return None;
                }
                (l.light_info[0] + l.light_info[1] + l.light_info[2]) / 3.0
            }
        };
        let alpha = 0.8 * (0.6 * alpha * light);
        if alpha <= 0.0 {
            return None;
        }
        // in front of the player's own square or behind it
        let nearer = if x + y < view.player[0] + view.player[1] {
            -1.4e-4
        } else {
            -1.499_999_9e-4
        };
        let floor = z.floor();
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        Some(std::array::from_fn(|i| {
            let at = [v.shadow[i].x, v.shadow[i].y, floor];
            let p = anchor_world_pixels(at);
            let (w, h) = view.viewport;
            ShadowVertex {
                position: [
                    (p[0] - view.camera_center[0]) * 2.0 * view.zoom / w as f32,
                    (view.camera_center[1] - p[1]) * 2.0 * view.zoom / h as f32,
                    square_depth(view.player, at) + nearer,
                ],
                uv: uv[i],
                alpha,
            }
        }))
    }

    /// The vehicles of a frame, over the opaque world and before the player and the translucent floors.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        vehicles: &[VehicleDraw],
        view: VehicleView,
    ) {
        let now = Instant::now();
        let before = self.at.replace(now);
        let seconds = before.map_or(1.0 / 60.0, |t| now.duration_since(t).as_secs_f64());
        let multiplier = zomboid_engine::zombie::game_time::GameTime {
            fps_multiplier: ((60.0 * seconds) as f32).min(5.0),
            ..Default::default()
        }
        .get_multiplier();
        self.frame += 1;
        self.take_files(device, queue);
        let mut uniforms: Vec<u8> = Vec::new();
        let mut draws = Vec::new();
        let mut quads: Vec<ShadowVertex> = Vec::new();
        let mut quad_binds = Vec::new();
        for v in vehicles {
            // well out of the picture: a vehicle and its shadow are under 8 squares long
            let p = anchor_world_pixels(v.at);
            let out = |i: usize, size: u32| {
                (p[i] - view.camera_center[i]).abs() > size as f32 * 0.5 / view.zoom + 768.0
            };
            if out(0, view.viewport.0) || out(1, view.viewport.1) {
                if self.files.seen.insert(v.id) {
                    self.ready(v);
                }
                continue;
            }
            // neither the body nor its shadow before all of it is here; one that is shown already does not blink when a
            // part of it changes. The first frame has no other to wait for.
            let shown = self.alphas.contains_key(&v.id) || self.frame == 1;
            if !shown && !self.ready(v) {
                continue;
            }
            let Some(alpha) = self.alpha(v, &view, multiplier) else {
                continue;
            };
            let name = shadow_texture(v).to_owned();
            if let Some([a, b, c, d]) = Self::shadow(v, &view, alpha) {
                if self.load_texture(device, queue, &name) {
                    let mut key = TextureKey::default();
                    key[0] = Some(name);
                    quad_binds.push(self.bind(device, queue, key));
                    quads.extend([a, b, c, a, c, d]);
                }
            }
            if alpha <= 0.0 {
                continue;
            }
            let kept = self.alphas.get_mut(&v.id).map(|a| &mut a.lights);
            let lit = lights(v, &view, kept.as_ref().and_then(|l| **l));
            if let Some(kept) = kept {
                *kept = Some(lit);
            }
            let (ambient, light_dir, light_col) = lit;
            let (zone_a, zone_b) = zones(v);
            for m in &v.models {
                let script = &m.model;
                let Some(kind) = shader_kind(script.shader_name.as_deref()) else {
                    continue;
                };
                let mesh = script.mesh_name.as_deref();
                let Some(mesh) = mesh.and_then(|n| self.mesh(device, n)) else {
                    continue;
                };
                let key = textures(&v.skin, script.texture_name.as_ref(), kind);
                let textures = self.bind(device, queue, key);
                let u = Uniform {
                    clip: clip_rows(v, &model_rows(m, &mesh.transform), &view),
                    ambient,
                    light_dir,
                    light_col,
                    paint: [v.paint[0], v.paint[1], v.paint[2], alpha],
                    params: [kind, v.rust, 0.0, 0.0],
                    zone_a,
                    zone_b,
                };
                uniforms.extend_from_slice(bytemuck::bytes_of(&u));
                uniforms.resize((draws.len() + 1) * STRIDE as usize, 0);
                draws.push(Draw { mesh, textures });
            }
        }
        let frame = self.frame;
        self.alphas.retain(|_, a| a.frame + 600 > frame);
        if self.files.seen.len() > 2 * vehicles.len() {
            let here: HashSet<i16> = vehicles.iter().map(|v| v.id).collect();
            self.files.seen.retain(|id| here.contains(id));
        }
        if draws.is_empty() && quads.is_empty() {
            return;
        }
        if uniforms.len() as u64 > self.uniforms.size() {
            let count = (draws.len() as u64).next_power_of_two();
            (self.uniforms, self.uniform_bind) =
                Self::uniform_buffer(device, &self.uniform_layout, count);
        }
        queue.write_buffer(&self.uniforms, 0, &uniforms);
        let bytes: &[u8] = bytemuck::cast_slice(&quads);
        let room = self.shadow_vertices.as_ref().map_or(0, wgpu::Buffer::size);
        if bytes.len() as u64 > room {
            self.shadow_vertices = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("vehicle shadows"),
                size: (bytes.len() as u64).next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vehicles"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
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
        if let Some(buffer) = self.shadow_vertices.as_ref().filter(|_| !quads.is_empty()) {
            queue.write_buffer(buffer, 0, bytes);
            pass.set_pipeline(&self.shadows);
            pass.set_bind_group(0, &self.uniform_bind, &[0]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            for (i, bind) in (0u32..).zip(&quad_binds) {
                pass.set_bind_group(1, &**bind, &[]);
                pass.draw(i * 6..i * 6 + 6, 0..1);
            }
        }
        pass.set_pipeline(&self.models);
        for (i, d) in (0u32..).zip(&draws) {
            pass.set_bind_group(0, &self.uniform_bind, &[i * STRIDE as u32]);
            pass.set_bind_group(1, &*d.textures, &[]);
            pass.set_vertex_buffer(0, d.mesh.vertices.slice(..));
            pass.set_index_buffer(d.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..d.mesh.count, 0, 0..1);
        }
    }
}

/// What Model.DrawVehicle binds: the vehicle's skin, or the model's own texture (the skin's without one).
fn textures(skin: &Skin, own: Option<&String>, kind: f32) -> TextureKey {
    if kind == 0.0 {
        let mut key = TextureKey::default();
        key[0] = own.or(skin.texture.as_ref()).cloned();
        return key;
    }
    [
        &skin.texture,
        &skin.texture_rust,
        &skin.texture_mask,
        &skin.texture_lights,
        &skin.texture_damage1_overlay,
        &skin.texture_damage1_shell,
        &skin.texture_damage2_overlay,
        &skin.texture_damage2_shell,
    ]
    .map(|n| n.clone().filter(|n| !n.trim().is_empty()))
}
