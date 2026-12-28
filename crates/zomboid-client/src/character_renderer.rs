//! First desktop Human rendering slice, separate from the tile painter.
//!
//! Original body geometry, UVs, texture and GPU skinning; world-isometric
//! projection from Core.DoPushIsoStuff. The desktop loads the shared tile/model
//! depth target; the isolated diagnostic path can still use private depth.
//! No clothing, hair, body masks, texture composition or per-square RGB lights.
use std::{path::Path, rc::Rc};
use wgpu::util::DeviceExt;
use zomboid_engine::org::lwjgl::util::vector::matrix4f::Matrix4f;
use zomboid_engine::zombie::core::skinnedmodel::model::{
    jassimp::imported_skinned_mesh::ImportedSkinnedMesh,
    vertex_buffer_object::{VertexArray, VertexType},
};
use zomboid_engine::zombie::core::skinnedmodel::{
    animation::pose::SkeletonPose, model::skinning_data::SkinningData,
};
#[path = "equipment_visual.rs"]
pub mod equipment_visual;
use equipment_visual::{EquipmentBinding, EquipmentVisual};
use zomboid_engine::zombie::core::skinnedmodel::shader::shader::ModelLightUniforms;

/// Original HumanVisual.getSkinTexture name (including optional body-hair suffix).
/// ModelInstanceTextureCreator.java:170 resolves it to this exact path.
pub fn load_body_texture(root: &Path, skin_name: &str) -> Result<(Vec<u8>, u32, u32), String> {
    if skin_name.is_empty()
        || !skin_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("invalid Human skin texture name {skin_name:?}"));
    }
    let path = zomboid_engine::zombie::modding::loaded_mods::path(
        root,
        &format!("media/textures/Body/{skin_name}.png"),
    );
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    zomboid_content::atlas::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Camera center is in the SAME world-pixel coordinates as the sprite shader;
/// position is the fractional world square coordinate (x,y,z), not screen pixels.
/// Pass AnimationPlayer.get_rendered_angle(), not the raw body angle.
#[derive(Clone, Copy, Debug)]
pub struct CharacterView {
    pub position: [f32; 3],
    pub rendered_angle: f32,
    pub camera_center: [f32; 2],
    pub zoom: f32,
    pub viewport: (u32, u32),
    pub ambient: f32,
    /// The original's light uniforms (`Shader.startCharacter`: `ModelInstance.PlayerData.updateLights` through
    /// `setLights`/`setAmbient`). `None`: one camera-facing light scaled by `ambient` (the UI previews and the
    /// characters that do not run `updateLights` yet; PLACEHOLDER).
    pub lights: Option<ModelLightUniforms>,
    /// Shared IsoDepthHelper depth at the model origin. None for isolated diagnostics.
    pub square_depth: Option<f32>,
    /// A UI3DModel's own camera (AnimatedModel.UIModelCamera) instead of the world's isometric one: `position`,
    /// `camera_center`, `zoom` and `square_depth` are then unused.
    pub ui_camera: Option<UiModelCamera>,
    /// `ModelSlotRenderData.alpha`: 1 is solid
    pub alpha: f32,
}

/// zombie.core.skinnedmodel.advancedanimation.AnimatedModel.UIModelCamera: what `DoRender(x, y, w, h, sizeV,
/// animPlayerAngle)` gives it (the viewport is `CharacterView::viewport`, the angle `rendered_angle`), plus the
/// model's `isometric` flag and the StateInfo `offset` (UI3DModel.Drawer.init's `setOffset(xOffset, newyOffset, 0)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiModelCamera {
    pub size_v: f32,
    pub isometric: bool,
    pub offset: [f32; 3],
}

/// zombie.core.skinnedmodel.advancedanimation.AnimatedModel.UIModelCamera.Begin (flipY false, as UI3DModel never sets
/// it): `projection = ortho(-sizeV * w/h, sizeV * w/h, -sizeV, sizeV, -100, 100) * scale(-sqrt(2048), sqrt(2048),
/// sqrt(2048))`, `modelView = [rotate(PI/6, X) *] rotate(angle [+ PI/4], Y) * translate(offset)`; the body's own
/// transform (AnimatedModelInstanceRenderData.xfrm) is the identity. Returns the clip rows for a skinned position and
/// the model-space direction towards the camera (the uniform's light, as the world path's).
fn ui_camera_rows(
    view: &CharacterView,
    cam: UiModelCamera,
) -> Result<([[f32; 4]; 3], [f32; 3]), String> {
    let (w, h) = view.viewport;
    if w == 0
        || h == 0
        || !cam.size_v.is_finite()
        || cam.size_v == 0.0
        || !view.rendered_angle.is_finite()
        || cam.offset.iter().any(|v| !v.is_finite())
    {
        return Err("invalid UI model camera".into());
    }
    let x_scale = w as f32 / h as f32;
    let f = 2048.0f32.sqrt();
    // the rotation part of modelView, rows
    let rot_y = |a: f32| {
        let (s, c) = a.sin_cos();
        [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
    };
    let mul = |a: [[f32; 3]; 3], b: [[f32; 3]; 3]| {
        let mut m = [[0.0f32; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
            }
        }
        m
    };
    let r = if cam.isometric {
        let (s, c) = (std::f32::consts::PI / 6.0).sin_cos();
        let rot_x = [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]];
        mul(
            rot_x,
            rot_y(view.rendered_angle + std::f32::consts::PI / 4.0),
        )
    } else {
        rot_y(view.rendered_angle)
    };
    // clip = P * S * R * (p + offset); GL's depth (z_ndc + 1) / 2 is wgpu's [0, 1] depth
    let scale = [
        -f / (cam.size_v * x_scale),
        f / cam.size_v,
        -f / 100.0 * 0.5,
    ];
    let mut rows = [[0.0f32; 4]; 3];
    for i in 0..3 {
        let t = r[i][0] * cam.offset[0] + r[i][1] * cam.offset[1] + r[i][2] * cam.offset[2];
        rows[i] = [
            r[i][0] * scale[i],
            r[i][1] * scale[i],
            r[i][2] * scale[i],
            t * scale[i] + if i == 2 { 0.5 } else { 0.0 },
        ];
    }
    Ok((rows, r[2]))
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CharacterUniform {
    clip_x: [f32; 4],
    clip_y: [f32; 4],
    clip_z: [f32; 4],
    // basicEffect.frag: AmbientColour (xyz) and Alpha (w), Light0..4Direction and Light0..4Colour (xyz), model space.
    ambient: [f32; 4],
    light_dir: [[f32; 4]; 5],
    light_col: [[f32; 4]; 5],
    // x = rigid equipment mode; remaining components preserve WGSL alignment.
    skin_mode: [u32; 4],
}

// Core.java:446,2547-2593. The 1920-wide projection normalization cancels
// viewport width in world pixels. tileScale=2 matches scene::TILE_W=128.
pub(crate) fn core_scale() -> f32 {
    (2.0f64.sqrt() / 2.0 / 10.0) as f32 / 1.5
}

pub(crate) fn rotate_y(p: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    [c * p[0] + s * p[2], p[1], -s * p[0] + c * p[2]]
}

fn rotate_x(p: [f32; 3], angle: f32) -> [f32; 3] {
    let (s, c) = angle.sin_cos();
    [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]]
}

pub(crate) fn camera_rotation(p: [f32; 3]) -> [f32; 3] {
    rotate_x(
        rotate_y(p, (std::f64::consts::PI * 3.0 / 4.0) as f32),
        (std::f64::consts::PI / 6.0) as f32,
    )
}

/// Apply the rightmost operations of original modelview in their exact order:
/// T(0,-.48,0), R_y(renderedAngle+pi), S(-1.5,1.5,1.5), camera rotations.
/// Translation of the character in the tile world is accounted for separately.
fn model_direction(p: [f32; 3], angle: f32) -> [f32; 3] {
    let r = rotate_y(p, angle + std::f32::consts::PI);
    camera_rotation([-1.5 * r[0], 1.5 * r[1], 1.5 * r[2]])
}

pub(crate) fn anchor_world_pixels(position: [f32; 3]) -> [f32; 2] {
    // Equivalent to camera_rotation([-x, z*2.44949, -y]) times
    // 1920*Core.scale, with Y inverted. Use the sprite constants exactly
    // to avoid drift at large world coordinates.
    use zomboid_scene::scene::{LEVEL_PX, TILE_H, TILE_W};
    [
        (position[0] - position[1]) * TILE_W as f32 * 0.5,
        (position[0] + position[1]) * TILE_H as f32 * 0.5 - position[2] * LEVEL_PX as f32,
    ]
}

fn uniforms(view: CharacterView) -> Result<CharacterUniform, String> {
    if let Some(cam) = view.ui_camera {
        let ([clip_x, clip_y, clip_z], light) = ui_camera_rows(&view, cam)?;
        if !view.ambient.is_finite() {
            return Err("invalid character camera".into());
        }
        return Ok(CharacterUniform {
            clip_x,
            clip_y,
            clip_z,
            ..lit(view, light)
        });
    }
    let (w, h) = view.viewport;
    if w == 0
        || h == 0
        || !view.zoom.is_finite()
        || view.zoom <= 0.0
        || !view.rendered_angle.is_finite()
        || !view.ambient.is_finite()
        || view
            .position
            .iter()
            .chain(view.camera_center.iter())
            .any(|x| !x.is_finite())
    {
        return Err("invalid character camera".into());
    }
    let anchor = anchor_world_pixels(view.position);
    let scale = core_scale();
    let px = 1920.0 * scale;
    let sx = 2.0 * view.zoom / w as f32;
    let sy = 2.0 * view.zoom / h as f32;
    let angle = view.rendered_angle;
    let x = model_direction([1.0, 0.0, 0.0], angle);
    let y = model_direction([0.0, 1.0, 0.0], angle);
    let z = model_direction([0.0, 0.0, 1.0], angle);
    let t = model_direction([0.0, -0.48, 0.0], angle);
    // PlayerCamera.calculateFixForJigglyModels compares the projected
    // model origin (including Core's -0.72 scaled model Y translation)
    // with the tile projection. FBORenderChunk offsets the entire world
    // by that difference and adjusts its chunk depth accordingly.
    // This client keeps the tile projection fixed, so subtract the common
    // model-origin translation instead; relative screen and depth are the
    // same. The isolated diagnostic preserves the former private view.
    let origin_shift = if view.square_depth.is_some() {
        [0.0; 3]
    } else {
        t
    };
    // ModelSlotRenderData.targetDepth subtracts the projected model origin.
    // Ortho near=-10, far=10, with WGPU depth [0,1].
    let depth = -scale / 20.0;
    Ok(CharacterUniform {
        clip_x: [
            x[0] * px * sx,
            y[0] * px * sx,
            z[0] * px * sx,
            (anchor[0] - view.camera_center[0] + origin_shift[0] * px) * sx,
        ],
        clip_y: [
            x[1] * px * sy,
            y[1] * px * sy,
            z[1] * px * sy,
            (view.camera_center[1] - anchor[1] + origin_shift[1] * px) * sy,
        ],
        clip_z: [
            x[2] * depth,
            y[2] * depth,
            z[2] * depth,
            view.square_depth.map_or(0.5 + t[2] * depth, |d| d - 1.0e-4),
        ],
        ..lit(view, [x[2] / 1.5, y[2] / 1.5, z[2] / 1.5])
    })
}

/// The three rows from the model space of `Core.DoPushIsoStuff` to clip space, for a view with a `square_depth`: the
/// model's origin gets that depth exactly (a character's is a little nearer).
pub(crate) fn model_view_rows(view: CharacterView) -> Result<[[f32; 4]; 3], String> {
    let mut u = uniforms(view)?;
    u.clip_z[3] = view.square_depth.unwrap_or(u.clip_z[3]);
    Ok([u.clip_x, u.clip_y, u.clip_z])
}

/// The light part of the uniform: the original's (`CharacterView::lights`), or one light from the camera direction
/// (`toward_camera`, model space) of strength `0.55 * ambient` over an ambient of `0.45 * ambient` (PLACEHOLDER).
fn lit(view: CharacterView, toward_camera: [f32; 3]) -> CharacterUniform {
    let v4 = |a: [f32; 3]| [a[0], a[1], a[2], 0.0];
    let (ambient, dir, col) = match view.lights {
        Some(u) => (u.ambient, u.direction, u.colour),
        None => {
            let a = view.ambient.clamp(0.0, 1.0);
            let mut dir = [[0.0, 1.0, 0.0]; 5];
            let mut col = [[0.0; 3]; 5];
            dir[0] = toward_camera;
            col[0] = [0.55 * a; 3];
            ([0.45 * a; 3], dir, col)
        }
    };
    CharacterUniform {
        clip_x: [0.0; 4],
        clip_y: [0.0; 4],
        clip_z: [0.0; 4],
        ambient: [ambient[0], ambient[1], ambient[2], view.alpha],
        light_dir: dir.map(v4),
        light_col: col.map(v4),
        skin_mode: [0; 4],
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

pub(crate) fn vertex_data(array: &VertexArray) -> Result<Vec<Vertex>, String> {
    if array.num_vertices <= 0
        || array.format.stride <= 0
        || i64::from(array.num_vertices) * i64::from(array.format.stride)
            != array.buffer.len() as i64
        || array.buffer.len() > i32::MAX as usize
    {
        return Err("invalid character vertex array size".into());
    }
    let element = |kind, bytes| {
        let i = array.format.index_of(kind);
        let e = array
            .format
            .elements
            .get(i as usize)
            .ok_or_else(|| format!("missing {kind:?}"))?;
        if e.byte_size < bytes || e.byte_offset < 0 || e.byte_offset > array.format.stride - bytes {
            return Err(format!("invalid {kind:?} layout"));
        }
        Ok(i as usize)
    };
    let p = element(VertexType::VertexArray, 12)?;
    let n = element(VertexType::NormalArray, 12)?;
    let uv = element(VertexType::TextureCoordArray, 8)?;
    let mut result = Vec::with_capacity(array.num_vertices as usize);
    for i in 0..array.num_vertices {
        let v = Vertex {
            position: std::array::from_fn(|k| array.get_element_float(i, p, k as i32)),
            normal: std::array::from_fn(|k| array.get_element_float(i, n, k as i32)),
            // ImportedSkinnedMesh already flips V (Java importer does likewise).
            // No second flip here.
            uv: std::array::from_fn(|k| array.get_element_float(i, uv, k as i32)),
        };
        if v.position
            .iter()
            .chain(v.normal.iter())
            .chain(v.uv.iter())
            .any(|f| !f.is_finite())
        {
            return Err(format!("non-finite character vertex {i}"));
        }
        result.push(v);
    }
    Ok(result)
}

/// Immutable GPU mesh layout. The imported float indices have already been
/// checked and converted to integer attributes, including zero-weight slots.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuVertex {
    base: Vertex,
    weights: [f32; 4],
    indices: [u32; 4],
}

/// The three explicit rows match the engine's CPU transform expressions.
/// Do not upload Matrix4f as a WGSL mat4: its field order is not that layout.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct BoneRows {
    rows: [[f32; 4]; 3],
}

impl From<&Matrix4f> for BoneRows {
    fn from(m: &Matrix4f) -> Self {
        Self {
            rows: [
                [m.m00, m.m01, m.m02, m.m03],
                [m.m10, m.m11, m.m12, m.m13],
                [m.m20, m.m21, m.m22, m.m23],
            ],
        }
    }
}

impl BoneRows {
    fn finite(&self) -> bool {
        self.rows.iter().flatten().all(|f| f.is_finite())
    }
}

/// Resolve layout once. Every bone index is required to exist, even when
/// its weight is zero or negative (HelperFunctions.TransformVertices).
struct PreparedVertices {
    vertices: Vec<GpuVertex>,
    required_bones: Option<usize>,
    positive_bones: Vec<usize>,
    infinite_weight: bool,
}

impl PreparedVertices {
    fn new(source: &VertexArray, base: Vec<Vertex>) -> Result<Self, String> {
        let w = source.format.index_of(VertexType::BlendWeightArray);
        let b = source.format.index_of(VertexType::BlendIndexArray);
        let skinned = w >= 0 || b >= 0;
        if skinned {
            for i in [w, b] {
                let e = source
                    .format
                    .elements
                    .get(i as usize)
                    .ok_or("incomplete skinning layout")?;
                if e.byte_size < 16
                    || e.byte_offset < 0
                    || e.byte_offset > source.format.stride - 16
                {
                    return Err("invalid skinning attribute layout".into());
                }
            }
        }
        let mut vertices = Vec::with_capacity(base.len());
        let mut required_bones = skinned.then_some(0usize);
        let mut positive_bones = std::collections::BTreeSet::new();
        let mut infinite_weight = false;
        for (i, base) in base.into_iter().enumerate() {
            let mut vertex = GpuVertex {
                base,
                weights: [0.; 4],
                indices: [0; 4],
            };
            if skinned {
                vertex.weights = std::array::from_fn(|k| {
                    source.get_element_float(i as i32, w as usize, k as i32)
                });
                for (k, index) in vertex.indices.iter_mut().enumerate() {
                    let f = source.get_element_float(i as i32, b as usize, k as i32);
                    if !f.is_finite() || f < 0. || f.fract() != 0. || f >= u32::MAX as f32 {
                        return Err(format!("invalid bone index {f} at vertex {i}"));
                    }
                    *index = f as u32;
                    let count = (*index as usize)
                        .checked_add(1)
                        .ok_or("bone index overflow")?;
                    required_bones = Some(required_bones.unwrap_or(0).max(count));
                    if vertex.weights[k] > 0. {
                        infinite_weight |= !vertex.weights[k].is_finite();
                        positive_bones.insert(*index as usize);
                    } else {
                        // CPU reference skips negative and unordered (NaN) weights.
                        // Do not rely on GPU comparisons of non-finite input.
                        vertex.weights[k] = 0.;
                    }
                }
            }
            vertices.push(vertex);
        }
        Ok(Self {
            vertices,
            required_bones,
            positive_bones: positive_bones.into_iter().collect(),
            infinite_weight,
        })
    }
}

/// Palette is owned by one mesh/actor, just like its view uniform. Its
/// allocation never changes while rendering, and packing costs O(bones).
struct PaletteUpload {
    required_bones: usize,
    positive_bones: Vec<usize>,
    infinite_weight: bool,
    rows: Vec<BoneRows>,
}

impl PaletteUpload {
    fn new(data: &PreparedVertices, rigid: bool, max_bytes: u64) -> Result<Self, String> {
        let required_bones = if rigid {
            1
        } else {
            data.required_bones.ok_or("missing skinning attributes")?
        };
        let bytes = (required_bones as u64)
            .checked_mul(std::mem::size_of::<BoneRows>() as u64)
            .ok_or("character palette size overflow")?;
        if bytes == 0 || bytes > max_bytes {
            return Err("character palette exceeds device storage limits".into());
        }
        Ok(Self {
            required_bones,
            positive_bones: if rigid {
                Vec::new()
            } else {
                data.positive_bones.clone()
            },
            infinite_weight: !rigid && data.infinite_weight,
            rows: Vec::with_capacity(required_bones),
        })
    }

    fn pack(&mut self, palette: &[Matrix4f]) -> Result<&[BoneRows], String> {
        if palette.len() < self.required_bones {
            return Err(format!(
                "skinning bone index {} is out of range",
                self.required_bones - 1
            ));
        }
        if self.infinite_weight {
            return Err("non-finite skinned vertex weight".into());
        }
        self.rows.clear();
        self.rows
            .extend(palette[..self.required_bones].iter().map(BoneRows::from));
        if self.positive_bones.iter().any(|&i| !self.rows[i].finite()) {
            return Err("non-finite skinned vertex matrix".into());
        }
        Ok(&self.rows)
    }

    fn pack_rigid(&mut self, matrix: &Matrix4f) -> Result<&[BoneRows], String> {
        let rows = BoneRows::from(matrix);
        if !rows.finite() {
            return Err("non-finite rigid equipment transform".into());
        }
        self.rows.clear();
        self.rows.push(rows);
        Ok(&self.rows)
    }
}

struct DepthTarget {
    size: (u32, u32),
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
}

impl DepthTarget {
    fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("character private depth"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        Self {
            size,
            _texture: texture,
            view,
        }
    }
}

pub struct CharacterRenderer {
    palette_upload: PaletteUpload,
    palette_buffer: wgpu::Buffer,
    mesh: Rc<GpuMesh>,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    shared: Rc<CharacterPipeline>,
    _texture: Rc<wgpu::Texture>,
    depth: Option<DepthTarget>,
    equipment: Vec<(CharacterRenderer, EquipmentBinding)>,
}

/// Identical shader, layout and sampler are shared by bodies and garments
/// on the same device and render target format.
// The registry owns no meshes: live renderers keep buffers and exact
// canonical byte keys alive. Dead entries are removed on the next lookup.
struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    vertex_key: Vec<GpuVertex>,
    index_key: Vec<u32>,
}
/// The textures of live renderers by the hash of the pixels and the size
type KnownTextures = std::collections::HashMap<(u64, (u32, u32)), std::rc::Weak<wgpu::Texture>>;
struct CharacterPipeline {
    meshes: std::cell::RefCell<std::collections::HashMap<u64, Vec<std::rc::Weak<GpuMesh>>>>,
    /// the zombies of one outfit wear one picture
    textures: std::cell::RefCell<KnownTextures>,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipeline: wgpu::RenderPipeline,
}
impl CharacterPipeline {
    /// The texture of these pixels: the one a live renderer has already, or a new one.
    fn texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba: &[u8],
        (width, height): (u32, u32),
    ) -> Rc<wgpu::Texture> {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        rgba.hash(&mut hash);
        let key = (hash.finish(), (width, height));
        let mut known = self.textures.borrow_mut();
        if let Some(t) = known.get(&key).and_then(std::rc::Weak::upgrade) {
            return t;
        }
        known.retain(|_, t| t.strong_count() != 0);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Human skin"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Match existing tile atlas's non-sRGB texture format.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            size,
        );
        let texture = Rc::new(texture);
        known.insert(key, Rc::downgrade(&texture));
        texture
    }
    fn mesh(
        &self,
        device: &wgpu::Device,
        vertices: Vec<GpuVertex>,
        indices: Vec<u32>,
    ) -> Rc<GpuMesh> {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        let vb: &[u8] = bytemuck::cast_slice(&vertices);
        vb.hash(&mut hash);
        indices.hash(&mut hash);
        let mut registry = self.meshes.borrow_mut();
        registry.retain(|_, entries| {
            entries.retain(|entry| entry.strong_count() != 0);
            !entries.is_empty()
        });
        let entries = registry.entry(hash.finish()).or_default();
        for entry in entries.iter().filter_map(std::rc::Weak::upgrade) {
            let old: &[u8] = bytemuck::cast_slice(&entry.vertex_key);
            if old == vb && entry.index_key == indices {
                return entry;
            }
        }
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared character immutable vertices"),
            contents: vb,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared character triangles"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let mesh = Rc::new(GpuMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            vertex_key: vertices,
            index_key: indices,
        });
        entries.push(Rc::downgrade(&mesh));
        mesh
    }
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Human skin sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<BoneRows>() as u64
                        ),
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("character.wgsl"));
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("character pipeline layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Uint32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Human skin render"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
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
        });
        Self {
            bgl,
            sampler,
            pipeline,
            meshes: Default::default(),
            textures: Default::default(),
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct InstanceResources {
    pub instances: usize,
    pub geometry_bytes: u64,
    pub dynamic_bytes: u64,
    pub texture_bytes: u64,
    pub depth_bytes: u64,
}
impl InstanceResources {
    pub fn add(&mut self, other: Self) {
        self.instances += other.instances;
        self.geometry_bytes += other.geometry_bytes;
        self.dynamic_bytes += other.dynamic_bytes;
        self.texture_bytes += other.texture_bytes;
        self.depth_bytes += other.depth_bytes;
    }
}
impl CharacterRenderer {
    /// Replace only the body diffuse map while retaining the imported mesh and live equipment instances.
    pub fn set_body_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba: &[u8],
        size: (u32, u32),
    ) -> Result<(), String> {
        let (w, h) = size;
        let expected = u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|n| n.checked_mul(4));
        if w == 0
            || h == 0
            || expected != Some(rgba.len() as u64)
            || w > device.limits().max_texture_dimension_2d
            || h > device.limits().max_texture_dimension_2d
        {
            return Err("invalid menu Human body texture".into());
        }
        let texture = self.shared.texture(device, queue, rgba, size);
        let view = texture.create_view(&Default::default());
        self.bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Human outfit bindings"),
            layout: &self.shared.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.shared.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.palette_buffer.as_entire_binding(),
                },
            ],
        });
        self._texture = texture;
        Ok(())
    }

    /// Render one transparent UI-sized Human image and synchronously read it back for ordered menu composition.
    /// This is used only when a UI3DModel appearance or view changes; callers cache unchanged results.
    /// A figure of its own size, left on the GPU; `read_preview` brings its pixels back.
    pub fn render_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        palette: &[Matrix4f],
        view: CharacterView,
        pose: &SkeletonPose,
        skinning: &SkinningData,
    ) -> Result<wgpu::Texture, String> {
        let (w, h) = view.viewport;
        if w == 0 || h == 0 {
            return Err("menu avatar: empty viewport".into());
        }
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("menu Human preview"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let target_view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear menu Human preview"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.render_inner(
            device,
            queue,
            &mut encoder,
            &target_view,
            palette,
            view,
            None,
            Some((pose, skinning)),
        )?;
        queue.submit([encoder.finish()]);
        Ok(target)
    }

    /// The pixels of a `render_preview` picture; waits for the GPU.
    pub fn read_preview(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
    ) -> Result<Vec<u8>, String> {
        let (w, h) = (target.width(), target.height());
        let mut encoder = device.create_command_encoder(&Default::default());
        let stride = w.saturating_mul(4).div_ceil(256).saturating_mul(256);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menu Human preview readback"),
            size: u64::from(stride) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| format!("menu avatar readback: {e}"))?;
        rx.recv()
            .map_err(|e| format!("menu avatar readback callback: {e}"))?
            .map_err(|e| format!("menu avatar map: {e}"))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("menu avatar mapped range: {e}"))?;
        let mut rgba =
            Vec::with_capacity((w as usize).saturating_mul(h as usize).saturating_mul(4));
        for row in data.chunks_exact(stride as usize) {
            rgba.extend_from_slice(&row[..w as usize * 4]);
        }
        drop(data);
        buffer.unmap();
        Ok(rgba)
    }

    pub(crate) fn mesh_resources(&self) -> (usize, u64) {
        let registry = self.shared.meshes.borrow();
        registry
            .values()
            .flatten()
            .filter_map(std::rc::Weak::upgrade)
            .fold((0, 0), |(n, b), m| {
                (n + 1, b + m.vertices.size() + m.indices.size())
            })
    }
    pub(crate) fn instance_resources(&self) -> InstanceResources {
        let size = self._texture.size();
        let mut out = InstanceResources {
            instances: 1,
            geometry_bytes: self.mesh.vertices.size() + self.mesh.indices.size(),
            dynamic_bytes: self.palette_buffer.size() + self.uniform.size(),
            texture_bytes: u64::from(size.width) * u64::from(size.height) * 4,
            depth_bytes: self
                .depth
                .as_ref()
                .map_or(0, |d| u64::from(d.size.0) * u64::from(d.size.1) * 4),
        };
        for (renderer, _) in &self.equipment {
            out.add(renderer.instance_resources());
        }
        out
    }

    /// Bind mesh must match the palette's target skeleton. Human assets come
    /// from AnimationClips::skinned_mesh or the original body mesh loader;
    /// no generated replacement geometry or fallback texture.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        mesh: &ImportedSkinnedMesh,
        rgba: &[u8],
        texture_size: (u32, u32),
    ) -> Result<Self, String> {
        Self::new_mesh(
            device,
            queue,
            Rc::new(CharacterPipeline::new(device, format)),
            &mesh.vertices,
            &mesh.elements,
            rgba,
            texture_size,
            false,
        )
    }

    pub fn new_sharing(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &ImportedSkinnedMesh,
        rgba: &[u8],
        size: (u32, u32),
    ) -> Result<Self, String> {
        Self::new_mesh(
            device,
            queue,
            self.shared.clone(),
            &mesh.vertices,
            &mesh.elements,
            rgba,
            size,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn new_mesh(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: Rc<CharacterPipeline>,
        source: &VertexArray,
        elements: &[i32],
        rgba: &[u8],
        texture_size: (u32, u32),
        rigid: bool,
    ) -> Result<Self, String> {
        let (w, h) = texture_size;
        let expected = u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|n| n.checked_mul(4));
        if w == 0
            || h == 0
            || expected != Some(rgba.len() as u64)
            || w > device.limits().max_texture_dimension_2d
            || h > device.limits().max_texture_dimension_2d
        {
            return Err("invalid Human body texture".into());
        }
        let data = vertex_data(source)?;
        if elements.is_empty()
            || !elements.len().is_multiple_of(3)
            || elements.len() > u32::MAX as usize
            || elements.iter().any(|&i| i < 0 || i as usize >= data.len())
        {
            return Err("invalid Human triangle indices".into());
        }
        let indices: Vec<u32> = elements.iter().map(|&i| i as u32).collect();
        let data = PreparedVertices::new(source, data)?;
        let palette_upload = PaletteUpload::new(
            &data,
            rigid,
            device
                .limits()
                .max_storage_buffer_binding_size
                .min(device.limits().max_buffer_size),
        )?;
        let palette_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character bone palette"),
            size: palette_upload.required_bones as u64 * std::mem::size_of::<BoneRows>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mesh = shared.mesh(device, data.vertices, indices);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("character view"),
            size: std::mem::size_of::<CharacterUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = shared.texture(device, queue, rgba, (w, h));
        let texture_view = texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("character bindings"),
            layout: &shared.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shared.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: palette_buffer.as_entire_binding(),
                },
            ],
        });
        Ok(Self {
            palette_upload,
            palette_buffer,
            mesh,
            uniform,
            bind,
            shared,
            _texture: texture,
            depth: None,
            equipment: Vec::new(),
        })
    }

    /// Atomically replace GPU equipment resources after a real loadout change.
    /// A failed upload leaves the previously successful resources intact.
    pub fn set_equipment(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _format: wgpu::TextureFormat,
        visuals: &[EquipmentVisual],
    ) -> Result<(), String> {
        let mut equipment = Vec::with_capacity(visuals.len());
        for visual in visuals {
            let mesh = Self::new_mesh(
                device,
                queue,
                self.shared.clone(),
                &visual.vertices,
                &visual.elements,
                &visual.rgba,
                visual.size,
                matches!(&visual.binding, EquipmentBinding::Rigid(_)),
            )?;
            equipment.push((mesh, visual.binding.clone()));
        }
        self.equipment = equipment;
        Ok(())
    }

    /// Body and equipment share the exact same camera and depth attachment.
    /// Rigid meshes use the model transform, not a skin-offset palette.
    /// Record only one character per instance per submission: the dynamic
    /// palette and uniform buffers are shared by all draws of that instance.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn render_equipped(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        palette: &[Matrix4f],
        view: CharacterView,
        shared_depth: Option<&wgpu::TextureView>,
        pose: &SkeletonPose,
        skinning: &SkinningData,
    ) -> Result<(), String> {
        self.render_inner(
            device,
            queue,
            encoder,
            target,
            palette,
            view,
            shared_depth,
            Some((pose, skinning)),
        )
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn render_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        palette: &[Matrix4f],
        view: CharacterView,
        shared_depth: Option<&wgpu::TextureView>,
        equipment_pose: Option<(&SkeletonPose, &SkinningData)>,
    ) -> Result<(), String> {
        let u = uniforms(view)?;
        let (w, h) = view.viewport;
        if w > device.limits().max_texture_dimension_2d
            || h > device.limits().max_texture_dimension_2d
        {
            return Err("character depth target exceeds device limits".into());
        }
        let rows = self.palette_upload.pack(palette)?;
        queue.write_buffer(&self.palette_buffer, 0, bytemuck::cast_slice(rows));
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        if let Some((pose, skin)) = equipment_pose {
            for (mesh, binding) in &mut self.equipment {
                let mut equipment_uniform = u;
                let rows = match binding {
                    EquipmentBinding::Rigid(binding) => {
                        equipment_uniform.skin_mode[0] = 1;
                        mesh.palette_upload
                            .pack_rigid(&binding.matrix(pose, skin)?)?
                    }
                    EquipmentBinding::Skinned(target) => {
                        let palette = pose.skin_transforms(skin, target)?;
                        mesh.palette_upload.pack(&palette)?
                    }
                };
                queue.write_buffer(&mesh.palette_buffer, 0, bytemuck::cast_slice(rows));
                queue.write_buffer(&mesh.uniform, 0, bytemuck::bytes_of(&equipment_uniform));
            }
        }
        if shared_depth.is_none() && self.depth.as_ref().is_none_or(|d| d.size != view.viewport) {
            self.depth = Some(DepthTarget::new(device, view.viewport));
        }
        let depth_view = shared_depth
            .or_else(|| self.depth.as_ref().map(|d| &d.view))
            .ok_or("missing character depth attachment")?;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Human character overlay"),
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
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: if shared_depth.is_some() {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    // The subsequent FBO translucent pass loads the world/model
                    // depth again. Discard is only legal for our private target.
                    store: if shared_depth.is_some() {
                        wgpu::StoreOp::Store
                    } else {
                        wgpu::StoreOp::Discard
                    },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.shared.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, self.mesh.vertices.slice(..));
        pass.set_index_buffer(self.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.mesh.index_key.len() as u32, 0, 0..1);
        if equipment_pose.is_some() {
            for (mesh, _) in &self.equipment {
                pass.set_pipeline(&mesh.shared.pipeline);
                pass.set_bind_group(0, &mesh.bind, &[]);
                pass.set_vertex_buffer(0, mesh.mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.mesh.index_key.len() as u32, 0, 0..1);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // CPU evaluation of the packed shader contract, independently compared
    // with the engine's original software skinning over imported vertices.
    fn shader_reference(v: &GpuVertex, rows: &[BoneRows], rigid: bool) -> Vertex {
        let linear =
            |m: &BoneRows, v: [f32; 3]| m.rows.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]);
        let mut out = Vertex {
            position: [0.; 3],
            normal: [0.; 3],
            uv: v.base.uv,
        };
        if rigid {
            let p = linear(&rows[0], v.base.position);
            let n = linear(&rows[0], v.base.normal);
            for k in 0..3 {
                out.position[k] = p[k] + rows[0].rows[k][3];
                out.normal[k] = n[k] + rows[0].rows[k][3] * 0.;
            }
        } else {
            for i in 0..4 {
                let weight = v.weights[i];
                if weight > 0. {
                    let m = &rows[v.indices[i] as usize];
                    let p = linear(m, v.base.position);
                    let n = linear(m, v.base.normal);
                    for k in 0..3 {
                        out.position[k] += (p[k] + m.rows[k][3]) * weight;
                        out.normal[k] += n[k] * weight;
                    }
                }
            }
        }
        out
    }

    #[test]
    fn prepared_skinning_matches_reference_bytes() -> Result<(), String> {
        use zomboid_engine::zombie::core::skinnedmodel::model::{
            software_skinning::skin_vertices, vertex_buffer_object::VertexFormat,
        };
        let mut fmt = VertexFormat::new(5);
        for (i, (kind, bytes)) in [
            (VertexType::VertexArray, 12),
            (VertexType::NormalArray, 12),
            (VertexType::TextureCoordArray, 8),
            (VertexType::BlendIndexArray, 16),
            (VertexType::BlendWeightArray, 16),
        ]
        .into_iter()
        .enumerate()
        {
            fmt.set_element(i, kind, bytes);
        }
        fmt.calculate();
        let mut source = VertexArray::new(&fmt, 7)?;
        for i in 0..7 {
            source.set_element3(i, 0, i as f32 * 0.75, -3., 4.);
            source.set_element3(i, 1, 0.5, -1., 2.);
            source.set_element2(i, 2, 0.125 * i as f32, 0.75);
            source.set_element4(i, 3, 0., 1., 2., if i == 1 { 2. } else { 3. });
            let weights = match i {
                0 => [0.25, 0.75, 0., -1.],
                1 => [0.125, 0.25, 0.5, 0.25],
                2 => [0., -1., f32::NAN, f32::NEG_INFINITY],
                _ => [0.375, 0.625, 0., 0.],
            };
            source.set_element4(i, 4, weights[0], weights[1], weights[2], weights[3]);
        }
        let prepared = PreparedVertices::new(&source, vertex_data(&source)?)?;
        assert_eq!(std::mem::size_of::<GpuVertex>(), 64);
        assert_eq!(std::mem::size_of::<BoneRows>(), 48);
        assert_eq!(std::mem::size_of::<CharacterUniform>(), 240);
        let mut upload = PaletteUpload::new(&prepared, false, 4 * 48)?;
        assert!(PaletteUpload::new(&prepared, false, 3 * 48).is_err());
        let m = Matrix4f {
            m00: 0.,
            m01: -1.,
            m10: 1.,
            m11: 0.,
            m03: 8.,
            ..Matrix4f::new()
        };
        let unused = Matrix4f {
            m00: f32::NAN,
            ..Matrix4f::new()
        };
        let palette = [Matrix4f::new(), m, Matrix4f::new(), unused];
        let reference = vertex_data(&skin_vertices(&source, &palette)?)?;
        let rows = upload.pack(&palette)?;
        let output: Vec<_> = prepared
            .vertices
            .iter()
            .map(|v| shader_reference(v, rows, false))
            .collect();
        assert_eq!(
            bytemuck::cast_slice::<Vertex, u8>(&output),
            bytemuck::cast_slice::<Vertex, u8>(&reference)
        );
        // Zero and negative weights still require a valid original index.
        assert!(upload.pack(&palette[..3]).is_err());
        let next = [m, Matrix4f::new(), m, unused];
        let reference = vertex_data(&skin_vertices(&source, &next)?)?;
        let rows = upload.pack(&next)?;
        let output: Vec<_> = prepared
            .vertices
            .iter()
            .map(|v| shader_reference(v, rows, false))
            .collect();
        assert_eq!(
            bytemuck::cast_slice::<Vertex, u8>(&output),
            bytemuck::cast_slice::<Vertex, u8>(&reference)
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires a working headless wgpu adapter"]
    fn gpu_mesh_sharing_keeps_mutable_instances_independent() -> Result<(), String> {
        use zomboid_engine::zombie::core::skinnedmodel::model::vertex_buffer_object::VertexFormat;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|e| e.to_string())?;
        let pipeline = Rc::new(CharacterPipeline::new(
            &device,
            wgpu::TextureFormat::Rgba8Unorm,
        ));
        let mut fmt = VertexFormat::new(3);
        for (i, (kind, bytes)) in [
            (VertexType::VertexArray, 12),
            (VertexType::NormalArray, 12),
            (VertexType::TextureCoordArray, 8),
        ]
        .into_iter()
        .enumerate()
        {
            fmt.set_element(i, kind, bytes);
        }
        fmt.calculate();
        let mut vertices = VertexArray::new(&fmt, 3)?;
        let a = CharacterRenderer::new_mesh(
            &device,
            &queue,
            pipeline.clone(),
            &vertices,
            &[0, 1, 2],
            &[255; 4],
            (1, 1),
            true,
        )?;
        let b = CharacterRenderer::new_mesh(
            &device,
            &queue,
            pipeline.clone(),
            &vertices,
            &[0, 1, 2],
            &[0; 4],
            (1, 1),
            true,
        )?;
        assert!(Rc::ptr_eq(&a.mesh, &b.mesh));
        assert_ne!(a.palette_buffer, b.palette_buffer);
        assert_ne!(a.uniform, b.uniform);
        assert!(!Rc::ptr_eq(&a._texture, &b._texture));
        assert_eq!(
            a.mesh_resources(),
            (1, a.instance_resources().geometry_bytes)
        );
        vertices.set_element3(0, 0, 1., 2., 3.);
        let c = CharacterRenderer::new_mesh(
            &device,
            &queue,
            pipeline,
            &vertices,
            &[0, 1, 2],
            &[255; 4],
            (1, 1),
            true,
        )?;
        assert!(!Rc::ptr_eq(&a.mesh, &c.mesh));
        assert!(Rc::ptr_eq(&a._texture, &c._texture));
        assert_eq!(a.mesh_resources().0, 2);
        drop(c);
        assert_eq!(a.mesh_resources().0, 1);
        Ok(())
    }

    #[test]
    fn rigid_equipment_uses_model_matrix_without_skinning_attributes() -> Result<(), String> {
        use zomboid_engine::zombie::core::skinnedmodel::model::vertex_buffer_object::VertexFormat;
        let mut fmt = VertexFormat::new(3);
        for (i, (kind, bytes)) in [
            (VertexType::VertexArray, 12),
            (VertexType::NormalArray, 12),
            (VertexType::TextureCoordArray, 8),
        ]
        .into_iter()
        .enumerate()
        {
            fmt.set_element(i, kind, bytes);
        }
        fmt.calculate();
        let mut source = VertexArray::new(&fmt, 1)?;
        source.set_element3(0, 0, 2., 3., 4.);
        source.set_element3(0, 1, 0., 2., 1.);
        source.set_element2(0, 2, 0.125, 0.75);
        let data = PreparedVertices::new(&source, vertex_data(&source)?)?;
        assert!(PaletteUpload::new(&data, false, 48).is_err());
        let mut upload = PaletteUpload::new(&data, true, 48)?;
        let matrix = Matrix4f {
            m00: 0.,
            m01: -2.,
            m10: 2.,
            m11: 0.,
            m22: 2.,
            m03: 8.,
            m13: -4.,
            m23: 6.,
            ..Matrix4f::new()
        };
        let rows = upload.pack_rigid(&matrix)?;
        let out = shader_reference(&data.vertices[0], rows, true);
        assert_eq!(out.position, [2., 0., 14.]);
        assert_eq!(out.normal, [-4., 0., 2.]);
        assert_eq!(out.uv, [0.125, 0.75]);
        assert!(upload
            .pack_rigid(&Matrix4f {
                m03: f32::NAN,
                ..matrix
            })
            .is_err());
        Ok(())
    }

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 0.0001, "{a} != {b}");
    }
    fn view() -> CharacterView {
        CharacterView {
            position: [10.25, 20.5, 1.0],
            rendered_angle: 0.0,
            camera_center: [0.0, 0.0],
            zoom: 1.0,
            viewport: (1920, 1080),
            ambient: 1.0,
            lights: None,
            square_depth: None,
            ui_camera: None,
            alpha: 1.0,
        }
    }
    #[test]
    fn java_camera_tile_projection_matches_world_sprites() {
        let px = 1920.0 * core_scale();
        for p in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.25, 0.5, 0.5]] {
            let r = camera_rotation([-p[0], p[2] * 2.44949, -p[1]]);
            let a = anchor_world_pixels(p);
            near(r[0] * px, a[0]);
            near(-r[1] * px, a[1]);
        }
    }
    #[test]
    fn offset_angle_zoom_and_camera_follow_original_order() {
        let mut v = view();
        v.camera_center = anchor_world_pixels(v.position);
        let a = uniforms(v).unwrap();
        // Origin offset -0.48 is independent of facing and below the anchor.
        near(a.clip_x[3], 0.0);
        near(
            a.clip_y[3],
            -0.48 * 1.5 * (std::f32::consts::PI / 6.0).cos() * 1920.0 * core_scale() * 2.0 / 1080.0,
        );
        v.rendered_angle = std::f32::consts::PI;
        let b = uniforms(v).unwrap();
        near(a.clip_x[0], -b.clip_x[0]);
        near(a.clip_y[2], -b.clip_y[2]);
        near(a.clip_y[3], b.clip_y[3]);
        v.zoom = 2.0;
        let c = uniforms(v).unwrap();
        near(c.clip_x[0], 2.0 * b.clip_x[0]);
        near(c.clip_y[3], 2.0 * b.clip_y[3]);
        assert_eq!(c.clip_z, b.clip_z);
        v.camera_center[0] += 32.0;
        near(uniforms(v).unwrap().clip_x[3], -32.0 * 4.0 / 1920.0);
    }
    #[test]
    fn shared_model_origin_matches_square_depth_minus_original_bias() {
        let mut v = view();
        v.square_depth = Some(0.24);
        let u = uniforms(v).unwrap();
        assert_eq!(u.clip_z[3], 0.24f32 - 1.0e-4);
        v.camera_center = anchor_world_pixels(v.position);
        let u = uniforms(v).unwrap();
        near(u.clip_x[3], 0.0);
        near(u.clip_y[3], 0.0);
    }

    #[test]
    fn private_depth_nearer_camera_is_smaller_and_invalid_view_rejected() {
        let mut v = view();
        let u = uniforms(v).unwrap();
        let d = [u.clip_z[0], u.clip_z[1], u.clip_z[2]];
        let n = u.light_dir[0];
        let near_depth = u.clip_z[3] + d[0] * n[0] + d[1] * n[1] + d[2] * n[2];
        assert!(near_depth < u.clip_z[3]);
        assert!((0.0..1.0).contains(&near_depth));
        v.viewport.0 = 0;
        assert!(uniforms(v).is_err());
    }
}
