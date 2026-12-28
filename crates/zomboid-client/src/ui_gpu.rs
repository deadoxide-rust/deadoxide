//! The menu's UI sprites drawn on the GPU (wgpu), as the original draws them through GL: one frame of the ported
//! sprite renderer (zomboid.core.SpriteRenderer's GenericSpriteRenderState, the TextureDraws UIManager.render queued)
//! replayed in order into an RGBA8 target with an 8-bit stencil buffer. Each glDraw is a quad with its texture
//! sampled bilinear (GL_LINEAR, clamped, over the power-of-two TextureID with transparent padding), times the
//! vertex colour, blended with the last glBlendFuncSeparate factors when GL_BLEND is on; the stencil entries
//! (GL_STENCIL_TEST, glStencilFunc/Op/Mask, glClear's stencil bit), glColorMask and GL_ALPHA_TEST with glAlphaFunc
//! become the pipeline's stencil state, write mask and a fragment discard, in GL's per-fragment order (alpha test,
//! stencil). The CPU rasterizer (zomboid_scene::ui_raster) models the same stream and stays the reference: the
//! shots compare the two (docs/COMPATIBILITY.md). PLACEHOLDER as in the reference: only axis-aligned quads, the
//! blend factors ZERO / ONE / SRC_ALPHA / ONE_MINUS_SRC_ALPHA (others as SRC_ALPHA / ONE_MINUS_SRC_ALPHA), no depth.
use std::collections::HashMap;

use zomboid_engine::zombie::core::opengl::vbo_renderer::{
    Mode, Run, RunShader, RunTexture, RunVertex,
};
use zomboid_engine::zombie::core::sprite_renderer::GenericSpriteRenderState;
use zomboid_engine::zombie::core::textures::texture_draw::Type;
use zomboid_scene::ui_raster::ImageCache;

const SHADER: &str = r#"
struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) col: vec4<f32>,
    @location(2) @interpolate(flat) afunc: u32,
    @location(3) @interpolate(flat) aref: f32,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) @interpolate(flat) params: vec3<f32>,
    @location(6) @interpolate(flat) outline: vec4<f32>,
};

@vertex
fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) col: vec4<f32>,
      @location(3) afunc: u32, @location(4) aref: f32, @location(5) kind: u32,
      @location(6) params: vec3<f32>, @location(7) outline: vec4<f32>) -> V {
    var o: V;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = uv;
    o.col = col;
    o.afunc = afunc;
    o.aref = aref;
    o.kind = kind;
    o.params = params;
    o.outline = outline;
    return o;
}

@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;

// glAlphaFunc: GL_NEVER + afunc (0 never .. 7 always), `alpha func ref`
fn alpha_pass(f: u32, a: f32, r: f32) -> bool {
    switch f {
        case 0u: { return false; }
        case 1u: { return a < r; }
        case 2u: { return a == r; }
        case 3u: { return a <= r; }
        case 4u: { return a > r; }
        case 5u: { return a != r; }
        case 6u: { return a >= r; }
        default: { return true; }
    }
}

// media/shaders/sdf.frag (vboRenderer_SDF.frag is the same): params = threshold, shadow, outlineThick
fn sdf(v: V) -> vec4<f32> {
    let threshold = v.params.x;
    let distance = textureSampleLevel(tex, samp, v.uv, 0.0).a;
    let fill = smoothstep(0.5 - threshold, 0.5 + threshold, distance);
    var text = vec4<f32>(v.col.rgb, v.col.a * fill);
    if (v.params.z != 0.5) {
        let color = mix(v.outline, v.col, fill);
        text = vec4<f32>(color.rgb, color.a * smoothstep(v.params.z - threshold, v.params.z + threshold, distance));
    }
    if (v.params.y == 1.0) {
        let d = textureSampleLevel(tex, samp, v.uv - vec2<f32>(-0.002, 0.002), 0.0).a;
        return mix(vec4<f32>(0.0, 0.0, 0.0, smoothstep(0.15, 0.85, d)), text, text.a);
    }
    return text;
}

// media/shaders/outline.frag: params.xy = stepSize, outline = outlineColor
fn outlined(v: V) -> vec4<f32> {
    var alpha = 8.0 * step(0.5, textureSampleLevel(tex, samp, v.uv, 0.0).a);
    for (var i = -1; i <= 1; i++) {
        for (var j = -1; j <= 1; j++) {
            if (i != 0 || j != 0) {
                let at = v.uv + v.params.xy * vec2<f32>(f32(i), f32(j));
                alpha -= step(0.5, textureSampleLevel(tex, samp, at, 0.0).a);
            }
        }
    }
    return vec4<f32>(v.outline.rgb, alpha * v.outline.a);
}

// vboRenderer_PositionColorUV, sdf, worldMapVisited and worldMapGrid (params.xy = UVOffset) of media/shaders
fn run_color(v: V) -> vec4<f32> {
    let texel = textureSampleLevel(tex, samp, v.uv, 0.0);
    switch v.kind {
        case 1u: {
            if (texel.a < 0.01) {
                discard;
            }
            return v.col * texel;
        }
        case 2u: { return sdf(v); }
        case 3u: {
            let hidden = vec4<f32>(v.col.rgb, texel.g * texel.r);
            return mix(hidden, vec4<f32>(0.5, 0.5, 0.5, 0.5 * texel.g), 1.0 - texel.r);
        }
        case 5u: { return outlined(v); }
        default: {
            let a = textureSampleLevel(tex, samp, v.uv - v.params.xy, 0.0);
            let b = textureSampleLevel(tex, samp, v.uv + v.params.xy, 0.0);
            return vec4<f32>(v.col.rgb, v.col.a * max(a.g * a.r, b.g * b.r));
        }
    }
}

@fragment
fn fs(v: V) -> @location(0) vec4<f32> {
    let plain = v.col * textureSample(tex, samp, v.uv);
    var c = plain;
    if (v.kind != 0u) {
        c = run_color(v);
    }
    if (!alpha_pass(v.afunc, c.a, v.aref)) {
        discard;
    }
    return c;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    col: [u8; 4],
    afunc: u32,
    aref: f32,
    /// The fragment of a generic draw's run (0: the sprites' own) and its uniforms
    kind: u32,
    params: [f32; 3],
    outline: [f32; 4],
}

impl Default for Vertex {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

/// The pipeline state a draw needs (what GL keeps as current state).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    /// GL_BLEND on: the colour factors
    blend: Option<(wgpu::BlendFactor, wgpu::BlendFactor)>,
    /// glColorMask's red, green, blue; alpha only for a transparent layer (an opaque frame stays opaque)
    write: u32,
    /// GL_STENCIL_TEST on: compare, sfail op, zpass op, read mask; and the stencil write mask (applies to the ops)
    stencil: Option<(
        wgpu::CompareFunction,
        wgpu::StencilOperation,
        wgpu::StencilOperation,
        u8,
    )>,
    write_mask: u8,
    /// GL_LINES instead of triangles
    lines: bool,
}

/// One draw call of the frame: its vertices, pipeline, texture and stencil reference.
struct Call {
    first: u32,
    count: u32,
    key: Key,
    tex: TexRef,
    reference: u32,
}

#[derive(Clone, PartialEq)]
enum TexRef {
    White,
    Path(String),
    /// A texture under one of the other samplers (`Wrap`)
    Wrapped(String, Wrap),
    Overlay(usize),
}

/// A run's glTexParameteri: GL_NEAREST minification and magnification, GL_REPEAT of s and t
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct Wrap {
    min_nearest: bool,
    mag_nearest: bool,
    repeat_s: bool,
    repeat_t: bool,
}

struct GpuTex {
    bind: wgpu::BindGroup,
    version: u64,
    size: (usize, usize),
    _tex: wgpu::Texture,
}

/// A preview image over the sprite stream: `UiRasterOverlay`, or its picture still on this GPU.
pub struct UiGpuOverlay<'a> {
    pub draw_index: usize,
    pub rect: [i32; 4],
    pub pixels: OverlayPixels<'a>,
}

#[derive(Clone, Copy)]
pub enum OverlayPixels<'a> {
    Rgba(&'a [u8]),
    Gpu(&'a wgpu::Texture),
}

/// The renderer's GPU objects: pipelines by state, textures by TextureID path, the stencil buffer.
pub struct UiGpu {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: HashMap<Key, wgpu::RenderPipeline>,
    textures: HashMap<String, GpuTex>,
    /// The textures' bindings under the samplers other than linear and clamped
    wrapped: HashMap<Wrap, (wgpu::Sampler, HashMap<String, wgpu::BindGroup>)>,
    /// Textures larger than the GPU allows, already logged
    too_big: std::collections::HashSet<String>,
    white: GpuTex,
    /// The target is cleared to transparent black, not opaque: the frame is a layer over the world (the UI FBO of
    /// UIManager.useUiFbo, drawn over the scene), whose alpha the sprite stream's separate blend factors accumulate
    pub transparent: bool,
    /// Draw over what the target already holds (a layer on the scene's frame) instead of clearing it
    pub load_existing: bool,
    stencil: Option<((u32, u32), wgpu::TextureView)>,
}

fn factor(f: i32, is_src: bool) -> wgpu::BlendFactor {
    use wgpu::BlendFactor as B;
    match f {
        0 => B::Zero,
        1 => B::One,
        770 => B::SrcAlpha,
        771 => B::OneMinusSrcAlpha,
        _ if is_src => B::SrcAlpha,
        _ => B::OneMinusSrcAlpha,
    }
}

fn compare(f: i32) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    match f {
        512 => C::Never,
        513 => C::Less,
        514 => C::Equal,
        515 => C::LessEqual,
        516 => C::Greater,
        517 => C::NotEqual,
        518 => C::GreaterEqual,
        _ => C::Always,
    }
}

fn stencil_op(op: i32) -> wgpu::StencilOperation {
    use wgpu::StencilOperation as S;
    match op {
        0 => S::Zero,
        7681 => S::Replace,
        7682 => S::IncrementClamp,
        7683 => S::DecrementClamp,
        5386 => S::Invert,
        34055 => S::IncrementWrap,
        34056 => S::DecrementWrap,
        _ => S::Keep,
    }
}

/// The GL state the stream sets (GL 1.x initial values).
struct GlState {
    blend: bool,
    src: i32,
    dst: i32,
    stencil_test: bool,
    alpha_test: bool,
    func: [i32; 3],
    op: [i32; 3],
    write_mask: u8,
    color_mask: [bool; 3],
    alpha_func: (i32, f32),
}

impl GlState {
    fn key(&self) -> Key {
        let mut write = 0;
        for (i, w) in [
            wgpu::ColorWrites::RED,
            wgpu::ColorWrites::GREEN,
            wgpu::ColorWrites::BLUE,
        ]
        .into_iter()
        .enumerate()
        {
            if self.color_mask[i] {
                write |= w.bits();
            }
        }
        Key {
            blend: self
                .blend
                .then(|| (factor(self.src, true), factor(self.dst, false))),
            write,
            stencil: self.stencil_test.then(|| {
                (
                    compare(self.func[0]),
                    stencil_op(self.op[0]),
                    stencil_op(self.op[2]),
                    self.func[2] as u8,
                )
            }),
            write_mask: self.write_mask,
            lines: false,
        }
    }
}

impl UiGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> UiGpu {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui"),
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        // GL_LINEAR, GL_CLAMP_TO_EDGE
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let white = Self::make_texture(device, queue, &bgl, &sampler, &[255; 4], 1, 1, 1, 1, 0);
        UiGpu {
            shader,
            layout,
            bgl,
            sampler,
            pipelines: HashMap::new(),
            textures: HashMap::new(),
            wrapped: HashMap::new(),
            too_big: Default::default(),
            white,
            transparent: false,
            load_existing: false,
            stencil: None,
        }
    }

    /// A `whw x hhw` texture holding the `w x h` image in its top-left corner (the rest zero: wgpu clears new
    /// textures), as a TextureID holds a non-power-of-two file.
    #[allow(clippy::too_many_arguments)]
    fn make_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        rgba: &[u8],
        w: usize,
        h: usize,
        whw: usize,
        hhw: usize,
        version: u64,
    ) -> GpuTex {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui texture"),
            size: wgpu::Extent3d {
                width: whw.max(1) as u32,
                height: hhw.max(1) as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self::write(queue, &tex, rgba, w, h);
        Self::bind_texture(device, bgl, sampler, tex, (w, h), version)
    }

    fn bind_texture(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        tex: wgpu::Texture,
        size: (usize, usize),
        version: u64,
    ) -> GpuTex {
        let bind = Self::bind_group(device, bgl, sampler, &tex);
        GpuTex {
            bind,
            version,
            size,
            _tex: tex,
        }
    }

    fn bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        tex: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        let view = tex.create_view(&Default::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui texture"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn write(queue: &wgpu::Queue, tex: &wgpu::Texture, rgba: &[u8], w: usize, h: usize) {
        if w == 0 || h == 0 {
            return;
        }
        queue.write_texture(
            tex.as_image_copy(),
            &rgba[..w * h * 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w as u32 * 4),
                rows_per_image: Some(h as u32),
            },
            wgpu::Extent3d {
                width: w as u32,
                height: h as u32,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The texture of a TextureID path, uploaded again when the cache's pixels changed (video and animated frames).
    fn texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut ImageCache,
        path: &str,
    ) -> bool {
        let loaded = cache.version(path);
        if loaded.is_some() && self.textures.get(path).map(|t| t.version) == loaded {
            return true;
        }
        let Some(im) = cache.image(path) else {
            return false;
        };
        // a texture the GPU cannot hold draws as missing (logged once) instead of aborting the window
        let max = device.limits().max_texture_dimension_2d as usize;
        if im.whw > max || im.hhw > max {
            if self.too_big.insert(path.to_string()) {
                log::error!(
                    "ui texture {path} is {}x{} (GPU max {max}): not drawn",
                    im.whw,
                    im.hhw
                );
            }
            return false;
        }
        match self.textures.get(path) {
            Some(t) if t.size == (im.w, im.h) && im.whw == im.w && im.hhw == im.h => {
                Self::write(queue, &t._tex, im.rgba, im.w, im.h);
                if let Some(t) = self.textures.get_mut(path) {
                    t.version = im.version;
                }
            }
            _ => {
                let t = Self::make_texture(
                    device,
                    queue,
                    &self.bgl,
                    &self.sampler,
                    im.rgba,
                    im.w,
                    im.h,
                    im.whw,
                    im.hhw,
                    im.version,
                );
                self.insert_texture(path, t);
            }
        }
        cache.release_pixels(path);
        true
    }

    fn insert_texture(&mut self, path: &str, t: GpuTex) {
        self.textures.insert(path.to_string(), t);
        for (_, binds) in self.wrapped.values_mut() {
            binds.remove(path);
        }
    }

    /// The texture of a generic draw's run, ready to bind: a TextureID's, or the run's own pixels.
    fn run_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &mut ImageCache,
        run: &Run,
    ) -> Option<TexRef> {
        let name = match &run.texture {
            None => return Some(TexRef::White),
            Some(RunTexture::Path(p)) => {
                if !self.texture(device, queue, cache, p) {
                    return None;
                }
                p.clone()
            }
            Some(RunTexture::Pixels {
                rgba,
                serial,
                width,
                height,
            }) => {
                let name = "WorldMapVisited".to_string();
                let (w, h) = ((*width).max(0) as usize, (*height).max(0) as usize);
                let max = device.limits().max_texture_dimension_2d as usize;
                if w == 0 || h == 0 || w > max || h > max || rgba.len() < w * h * 4 {
                    return None;
                }
                match self.textures.get_mut(&name) {
                    Some(t) if t.size == (w, h) => {
                        if t.version != *serial {
                            Self::write(queue, &t._tex, rgba, w, h);
                            t.version = *serial;
                        }
                    }
                    _ => {
                        let t = Self::make_texture(
                            device,
                            queue,
                            &self.bgl,
                            &self.sampler,
                            rgba,
                            w,
                            h,
                            w,
                            h,
                            *serial,
                        );
                        self.insert_texture(&name, t);
                    }
                }
                name
            }
        };
        let wrap = Wrap {
            min_nearest: run.min_filter == 9728,
            mag_nearest: run.mag_filter == 9728,
            repeat_s: run.clamp_s == 10497,
            repeat_t: run.clamp_t == 10497,
        };
        if wrap == Wrap::default() {
            return Some(TexRef::Path(name));
        }
        let (sampler, binds) = self.wrapped.entry(wrap).or_insert_with(|| {
            let filter = |nearest| match nearest {
                true => wgpu::FilterMode::Nearest,
                false => wgpu::FilterMode::Linear,
            };
            let address = |repeat| match repeat {
                true => wgpu::AddressMode::Repeat,
                false => wgpu::AddressMode::ClampToEdge,
            };
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("ui run"),
                mag_filter: filter(wrap.mag_nearest),
                min_filter: filter(wrap.min_nearest),
                address_mode_u: address(wrap.repeat_s),
                address_mode_v: address(wrap.repeat_t),
                ..Default::default()
            });
            (sampler, HashMap::new())
        });
        if !binds.contains_key(&name) {
            let t = self.textures.get(&name)?;
            let bind = Self::bind_group(device, &self.bgl, sampler, &t._tex);
            binds.insert(name.clone(), bind);
        }
        Some(TexRef::Wrapped(name, wrap))
    }

    fn pipeline(&mut self, device: &wgpu::Device, key: Key) {
        if self.pipelines.contains_key(&key) {
            return;
        }
        let face = |(c, fail, pass, _): (
            wgpu::CompareFunction,
            wgpu::StencilOperation,
            wgpu::StencilOperation,
            u8,
        )| wgpu::StencilFaceState {
            compare: c,
            fail_op: fail,
            depth_fail_op: pass,
            pass_op: pass,
        };
        let (face, read_mask, write_mask) = match key.stencil {
            Some(s) => (face(s), u32::from(s.3), u32::from(key.write_mask)),
            // GL_STENCIL_TEST off: every fragment passes and the stencil buffer is left as it is
            None => (wgpu::StencilFaceState::IGNORE, 0xff, 0),
        };
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4, 3 => Uint32, 4 => Float32, 5 => Uint32, 6 => Float32x3, 7 => Float32x4];
        let p = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ui"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: key.blend.map(|(src, dst)| wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: src,
                            dst_factor: dst,
                            operation: wgpu::BlendOperation::Add,
                        },
                        // a layer's coverage (`1 - what shows through`): what is under it is kept by the colour's
                        // destination factor, as glBlendFuncSeparate(770, 771, 1, 771) of UIFBOStyle does
                        alpha: wgpu::BlendComponent {
                            src_factor: if dst == wgpu::BlendFactor::One {
                                wgpu::BlendFactor::Zero
                            } else {
                                wgpu::BlendFactor::One
                            },
                            dst_factor: dst,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::from_bits_truncate(key.write),
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: if key.lines {
                    wgpu::PrimitiveTopology::LineList
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                },
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Stencil8,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: face,
                    back: face,
                    read_mask,
                    write_mask,
                },
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(key, p);
    }

    /// The frame's sprites (with the avatar previews inserted at their places in the stream) into `target`, a
    /// `size` RGBA8 texture with RENDER_ATTACHMENT; the frame starts black, the stencil buffer 0
    /// (Core.StartFrameUI's glClear).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size: (u32, u32),
        state: &GenericSpriteRenderState,
        cache: &mut ImageCache,
        overlays: &[UiGpuOverlay<'_>],
    ) {
        let (fw, fh) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let ndc = |x: f32, y: f32| [x / fw * 2.0 - 1.0, 1.0 - y / fh * 2.0];
        let mut verts: Vec<Vertex> = Vec::new();
        let mut calls: Vec<Call> = Vec::new();
        let quad = |verts: &mut Vec<Vertex>,
                    [x0, y0, x1, y1]: [f32; 4],
                    [u0, v0, u1, v1]: [f32; 4],
                    col: [u8; 4],
                    alpha: (i32, f32)| {
            let first = verts.len() as u32;
            let afunc = (alpha.0 - 512).clamp(0, 7) as u32;
            let v = |x: f32, y: f32, u: f32, w: f32| Vertex {
                pos: ndc(x, y),
                uv: [u, w],
                col,
                afunc,
                aref: alpha.1,
                ..Default::default()
            };
            verts.extend_from_slice(&[
                v(x0, y0, u0, v0),
                v(x1, y0, u1, v0),
                v(x0, y1, u0, v1),
                v(x1, y0, u1, v0),
                v(x1, y1, u1, v1),
                v(x0, y1, u0, v1),
            ]);
            first
        };
        let mut gl = GlState {
            blend: true,
            src: 770,
            dst: 771,
            stencil_test: false,
            alpha_test: false,
            func: [519, 0, 255],
            op: [7680, 7680, 7680],
            write_mask: 255,
            color_mask: [true; 3],
            alpha_func: (519, 0.0),
        };
        // a preview image: premultiplied, over what is there (ui_raster's composite_overlay), no GL state
        let overlay_key = Key {
            blend: Some((wgpu::BlendFactor::One, wgpu::BlendFactor::OneMinusSrcAlpha)),
            write: wgpu::ColorWrites::COLOR.bits(),
            stencil: None,
            write_mask: 0,
            lines: false,
        };
        let add_overlay = |verts: &mut Vec<Vertex>, calls: &mut Vec<Call>, i: usize| {
            let [x, y, w, h] = overlays[i].rect;
            if w <= 0 || h <= 0 {
                return;
            }
            let (x0, y0) = (x as f32, y as f32);
            let first = quad(
                verts,
                [x0, y0, x0 + w as f32, y0 + h as f32],
                [0.0, 0.0, 1.0, 1.0],
                [255; 4],
                (519, 0.0),
            );
            calls.push(Call {
                first,
                count: 6,
                key: overlay_key,
                tex: TexRef::Overlay(i),
                reference: 0,
            });
        };
        let sprites = &state.sprite[..state.num_sprites];
        for (draw_index, d) in sprites.iter().enumerate() {
            for i in (0..overlays.len()).filter(|&i| overlays[i].draw_index == draw_index) {
                add_overlay(&mut verts, &mut calls, i);
            }
            match d.r#type {
                Type::GlBlendFuncSeparate => (gl.src, gl.dst) = (d.a, d.b),
                Type::GlEnable | Type::GlDisable => {
                    let on = d.r#type == Type::GlEnable;
                    match d.a {
                        3042 => gl.blend = on,
                        2960 => gl.stencil_test = on,
                        3008 => gl.alpha_test = on,
                        _ => {}
                    }
                }
                Type::GlStencilFunc => gl.func = [d.a, d.b, d.c],
                Type::GlStencilOp => gl.op = [d.a, d.b, d.c],
                Type::GlStencilMask => gl.write_mask = d.a as u8,
                Type::GlColorMask => gl.color_mask = [d.a != 0, d.b != 0, d.c != 0],
                Type::GlAlphaFunc => gl.alpha_func = (d.a, d.f1),
                Type::GlClear => {
                    // GL_STENCIL_BUFFER_BIT: 0 through the write mask, as a full-frame quad that only writes the
                    // stencil (glClear ignores the stencil test and the colour mask)
                    if d.a & 1024 != 0 {
                        let first =
                            quad(&mut verts, [0.0, 0.0, fw, fh], [0.0; 4], [0; 4], (519, 0.0));
                        calls.push(Call {
                            first,
                            count: 6,
                            key: Key {
                                blend: None,
                                write: 0,
                                stencil: Some((
                                    wgpu::CompareFunction::Always,
                                    wgpu::StencilOperation::Zero,
                                    wgpu::StencilOperation::Zero,
                                    0xff,
                                )),
                                write_mask: gl.write_mask,
                                lines: false,
                            },
                            tex: TexRef::White,
                            reference: 0,
                        });
                    }
                }
                Type::DrawModel => {
                    for run in d.drawer.iter().flat_map(|runs| runs.iter()) {
                        let Some(tex) = self.run_texture(device, queue, cache, run) else {
                            continue;
                        };
                        let first = verts.len() as u32;
                        run_vertices(run, &ndc, &mut verts);
                        calls.push(Call {
                            first,
                            count: verts.len() as u32 - first,
                            key: Key {
                                lines: run.mode == Mode::Lines,
                                ..gl.key()
                            },
                            tex,
                            reference: gl.func[1].clamp(0, 255) as u32,
                        });
                    }
                }
                Type::GlDraw => {
                    // an untextured draw that is not a one-colour rectangle from its top left (the world map's drop
                    // shadow, a rotated line): its own corners and colours, the triangles 0-1-3 and 1-2-3
                    let rect = d.x0 == d.x3
                        && d.x1 == d.x2
                        && d.y0 == d.y1
                        && d.y2 == d.y3
                        && d.x1 > d.x0
                        && d.y2 > d.y0;
                    if d.tex.is_none() && !(rect && d.single_col) {
                        let alpha = if gl.alpha_test {
                            gl.alpha_func
                        } else {
                            (519, 0.0)
                        };
                        let afunc = (alpha.0 - 512).clamp(0, 7) as u32;
                        let corner = |x: f32, y: f32, c: i32| Vertex {
                            pos: ndc(x, y),
                            uv: [0.0, 0.0],
                            col: (c as u32).to_le_bytes(),
                            afunc,
                            aref: alpha.1,
                            ..Default::default()
                        };
                        let p = [
                            corner(d.x0, d.y0, d.col0),
                            corner(d.x1, d.y1, d.col1),
                            corner(d.x2, d.y2, d.col2),
                            corner(d.x3, d.y3, d.col3),
                        ];
                        let first = verts.len() as u32;
                        verts.extend_from_slice(&[p[0], p[1], p[3], p[1], p[2], p[3]]);
                        calls.push(Call {
                            first,
                            count: 6,
                            key: gl.key(),
                            tex: TexRef::White,
                            reference: gl.func[1].clamp(0, 255) as u32,
                        });
                        continue;
                    }
                    let (qw, qh) = (d.x1 - d.x0, d.y2 - d.y0);
                    if qw <= 0.0 || qh <= 0.0 {
                        continue;
                    }
                    let tex = match d.tex.as_ref().map(|t| t.borrow().data_path.clone()) {
                        Some(p) => {
                            if !self.texture(device, queue, cache, &p) {
                                continue;
                            }
                            TexRef::Path(p)
                        }
                        None => TexRef::White,
                    };
                    let alpha = if gl.alpha_test {
                        gl.alpha_func
                    } else {
                        (519, 0.0)
                    };
                    let first = quad(
                        &mut verts,
                        [d.x0, d.y0, d.x1, d.y2],
                        [d.u0, d.v0, d.u1, d.v2],
                        (d.col0 as u32).to_le_bytes(),
                        alpha,
                    );
                    if let Some([x, y, color @ ..]) = d.outline {
                        for v in &mut verts[first as usize..] {
                            v.kind = 5;
                            v.params = [x, y, 0.0];
                            v.outline = color;
                        }
                    }
                    calls.push(Call {
                        first,
                        count: 6,
                        key: gl.key(),
                        tex,
                        reference: gl.func[1].clamp(0, 255) as u32,
                    });
                }
            }
        }
        for i in (0..overlays.len()).filter(|&i| overlays[i].draw_index >= sprites.len()) {
            add_overlay(&mut verts, &mut calls, i);
        }
        // the overlays' pixels, as textures of their own size
        let overlay_tex: Vec<Option<GpuTex>> = overlays
            .iter()
            .map(|o| {
                let [_, _, w, h] = o.rect;
                let (w, h) = (w.max(0) as usize, h.max(0) as usize);
                let rgba = match o.pixels {
                    OverlayPixels::Rgba(rgba) => rgba,
                    OverlayPixels::Gpu(tex) => {
                        return Some(Self::bind_texture(
                            device,
                            &self.bgl,
                            &self.sampler,
                            tex.clone(),
                            (w, h),
                            0,
                        ))
                    }
                };
                (w > 0 && h > 0 && rgba.len() == w * h * 4).then(|| {
                    Self::make_texture(device, queue, &self.bgl, &self.sampler, rgba, w, h, w, h, 0)
                })
            })
            .collect();
        // the layer keeps its coverage in alpha; without it the composition over the world would only add light
        if self.transparent {
            for c in calls.iter_mut().filter(|c| c.key.write != 0) {
                c.key.write |= wgpu::ColorWrites::ALPHA.bits();
            }
        }
        for c in &calls {
            self.pipeline(device, c.key);
        }
        if self.stencil.as_ref().map(|s| s.0) != Some(size) {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ui stencil"),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Stencil8,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.stencil = Some((size, t.create_view(&Default::default())));
        }
        let vbuf = (!verts.is_empty()).then(|| {
            wgpu::util::DeviceExt::create_buffer_init(
                device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some("ui vertices"),
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                },
            )
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let Some((_, stencil)) = self.stencil.as_ref() else {
                return;
            };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if self.load_existing {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(if self.transparent {
                                wgpu::Color::TRANSPARENT
                            } else {
                                wgpu::Color::BLACK
                            })
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: stencil,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(vbuf) = &vbuf {
                pass.set_vertex_buffer(0, vbuf.slice(..));
                // sprites that share all state follow each other in the buffer: one draw
                let mut runs = calls.iter().peekable();
                while let Some(c) = runs.next() {
                    let mut end = c.first + c.count;
                    while runs.peek().is_some_and(|n| {
                        n.first == end
                            && n.key == c.key
                            && n.reference == c.reference
                            && n.tex == c.tex
                    }) {
                        end += runs.next().map_or(0, |n| n.count);
                    }
                    let bind = match &c.tex {
                        TexRef::White => &self.white.bind,
                        TexRef::Path(p) => match self.textures.get(p) {
                            Some(t) => &t.bind,
                            None => continue,
                        },
                        TexRef::Wrapped(p, wrap) => {
                            match self.wrapped.get(wrap).and_then(|(_, binds)| binds.get(p)) {
                                Some(bind) => bind,
                                None => continue,
                            }
                        }
                        TexRef::Overlay(i) => match &overlay_tex[*i] {
                            Some(t) => &t.bind,
                            None => continue,
                        },
                    };
                    let Some(p) = self.pipelines.get(&c.key) else {
                        continue;
                    };
                    pass.set_pipeline(p);
                    pass.set_bind_group(0, bind, &[]);
                    pass.set_stencil_reference(c.reference);
                    pass.draw(c.first..end, 0..1);
                }
            }
        }
        queue.submit([enc.finish()]);
    }
}

/// A run's vertices as a triangle list (GL_QUADS as 0-1-2 and 0-2-3) or a line list.
/// shortcut: GL_LINE_SMOOTH is not modelled (a line is one aliased pixel), antialias them when a shot shows it.
fn run_vertices(run: &Run, ndc: &impl Fn(f32, f32) -> [f32; 2], verts: &mut Vec<Vertex>) {
    let (kind, params, outline) = match run.shader {
        RunShader::Default => (u32::from(run.texture.is_some()), [0.0; 3], [0.0; 4]),
        RunShader::Sdf {
            threshold,
            shadow,
            outline_thick,
            outline_color,
        } => (2, [threshold, shadow, outline_thick], outline_color),
        RunShader::WorldMapVisited => (3, [0.0; 3], [0.0; 4]),
        RunShader::WorldMapGrid { uv_offset: [u, v] } => (4, [u, v, 0.0], [0.0; 4]),
    };
    let vertex = |v: &RunVertex| Vertex {
        pos: ndc(v.xy[0], v.xy[1]),
        uv: v.uv,
        col: v.rgba.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
        afunc: 7,
        kind,
        params,
        outline,
        ..Default::default()
    };
    match run.mode {
        Mode::Quads => verts.extend(
            run.vertices
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|q| [0, 1, 2, 0, 2, 3].map(|i| vertex(&q[i]))),
        ),
        Mode::Triangles | Mode::Lines => verts.extend(run.vertices.iter().map(vertex)),
    }
}

/// A `size` RGBA8 texture the UI is drawn into and that can be sampled and read back.
pub fn target(device: &wgpu::Device, size: (u32, u32)) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ui frame"),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// The pixels of a `target` texture (tightly packed RGBA8 rows).
pub fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    size: (u32, u32),
) -> anyhow::Result<Vec<u8>> {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let stride = (w * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ui readback"),
        size: u64::from(stride) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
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
    queue.submit([enc.finish()]);
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| anyhow::anyhow!("ui readback: {e}"))?;
    rx.recv()??;
    let data = slice
        .get_mapped_range()
        .map_err(|e| anyhow::anyhow!("ui readback map: {e}"))?;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in data.chunks_exact(stride as usize) {
        rgba.extend_from_slice(&row[..(w * 4) as usize]);
    }
    drop(data);
    buffer.unmap();
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shader_is_valid() {
        use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
        let module = wgpu::naga::front::wgsl::parse_str(super::SHADER).expect("ui shader");
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .expect("valid ui shader");
    }
}
