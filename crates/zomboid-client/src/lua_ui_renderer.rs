//! Ordered WGPU presentation of the original Lua UI's Java draw calls.
//! The layout and colours are entirely supplied by the runtime. Fonts and
//! textures are loaded from the user's own installation, never substituted.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use wgpu::util::DeviceExt;
use zomboid_engine::zombie::lua::ui_runtime::{DrawCommand, Rect};

const SHADER: &str = r#"
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
struct Output {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) kind: f32,
};
@vertex fn vs_main(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>,
                   @location(2) color: vec4<f32>, @location(3) kind: f32) -> Output {
    return Output(vec4<f32>(pos, 0.0, 1.0), uv, color, kind);
}
@fragment fn fs_solid(input: Output) -> @location(0) vec4<f32> {
    return input.color;
}
@fragment fn fs_image(input: Output) -> @location(0) vec4<f32> {
    let texel = textureSample(image, image_sampler, input.uv);
    let rgb = select(texel.rgb, vec3<f32>(1.0), input.kind > 1.5);
    return vec4<f32>(rgb * input.color.rgb, texel.a * input.color.a);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    kind: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct Batch {
    texture: Option<String>,
    clip: [u32; 4],
    start: u32,
    end: u32,
}

struct Image {
    bind: wgpu::BindGroup,
    size: [u32; 2],
}

pub struct LuaUiRenderer {
    root: PathBuf,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    solid: wgpu::RenderPipeline,
    image: wgpu::RenderPipeline,
    cache: HashMap<String, Image>,
}

fn scissor(rect: Rect, width: u32, height: u32) -> Option<[u32; 4]> {
    if rect.iter().any(|x| !x.is_finite()) || rect[2] <= 0.0 || rect[3] <= 0.0 {
        return None;
    }
    let x = rect[0].floor().max(0.0).min(width as f32) as u32;
    let y = rect[1].floor().max(0.0).min(height as f32) as u32;
    let right = (rect[0] + rect[2]).ceil().max(0.0).min(width as f32) as u32;
    let bottom = (rect[1] + rect[3]).ceil().max(0.0).min(height as f32) as u32;
    (right > x && bottom > y).then(|| [x, y, right - x, bottom - y])
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn quad(
    vertices: &mut Vec<Vertex>,
    batches: &mut Vec<Batch>,
    texture: Option<&str>,
    clip: [u32; 4],
    viewport: [f32; 2],
    rect: Rect,
    uv: Rect,
    color: [f32; 4],
    kind: f32,
) {
    if rect.iter().chain(color.iter()).any(|x| !x.is_finite())
        || rect[2] <= 0.0
        || rect[3] <= 0.0
        || color[3] <= 0.0
    {
        return;
    }
    let [x, y, w, h] = rect;
    let [u, v, uw, vh] = uv;
    let start = vertices.len() as u32;
    for (dx, dy) in [
        (0.0, 0.0),
        (1.0, 0.0),
        (0.0, 1.0),
        (0.0, 1.0),
        (1.0, 0.0),
        (1.0, 1.0),
    ] {
        vertices.push(Vertex {
            pos: [
                2.0 * (x + dx * w) / viewport[0] - 1.0,
                1.0 - 2.0 * (y + dy * h) / viewport[1],
            ],
            uv: [u + dx * uw, v + dy * vh],
            color,
            kind,
        });
    }
    let end = vertices.len() as u32;
    if let Some(last) = batches.last_mut() {
        if last.texture.as_deref() == texture && last.clip == clip {
            last.end = end;
            return;
        }
    }
    batches.push(Batch {
        texture: texture.map(str::to_owned),
        clip,
        start,
        end,
    });
}

fn load_image(root: &Path, key: &str) -> Result<(Vec<u8>, u32, u32), String> {
    if let Some(pack_page) = key.strip_prefix("@pack@/") {
        let (pack, page) = pack_page
            .split_once('/')
            .ok_or_else(|| format!("invalid UI pack path {key}"))?;
        if pack.is_empty() || page.is_empty() || pack.contains(['/', '\\']) || pack == ".." {
            return Err(format!("invalid UI pack path {key}"));
        }
        let path = zomboid_engine::zombie::modding::loaded_mods::path(
            root,
            &format!("media/texturepacks/{pack}.pack"),
        );
        let mut file = zomboid_content::pack::PackFile::open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let pages = file
            .pages()
            .map_err(|e| format!("{}: {e:?}", path.display()))?;
        let page = pages
            .iter()
            .find(|p| p.name == page)
            .ok_or_else(|| format!("missing UI texture page {key}"))?;
        let png = file
            .read(page.png.clone())
            .map_err(|e| format!("{key}: {e:?}"))?;
        zomboid_content::atlas::decode_png(&png).map_err(|e| format!("{key}: {e}"))
    } else {
        let path = root.join(key);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        zomboid_content::atlas::decode_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    layout: &wgpu::PipelineLayout,
    entry: &str,
) -> wgpu::RenderPipeline {
    let attrs = wgpu::vertex_attr_array![0=>Float32x2,1=>Float32x2,2=>Float32x4,3=>Float32];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attrs,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl LuaUiRenderer {
    pub fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        root: &Path,
    ) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lua UI image"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Lua UI"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let solid_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Lua UI solid"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let image_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Lua UI image"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let solid = pipeline(device, &shader, format, &solid_layout, "fs_solid");
        let image = pipeline(device, &shader, format, &image_layout, "fs_image");
        Ok(Self {
            root,
            layout,
            sampler,
            solid,
            image,
            cache: HashMap::new(),
        })
    }

    fn image_size(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
    ) -> Result<[u32; 2], String> {
        if let Some(image) = self.cache.get(path) {
            return Ok(image.size);
        }
        let (pixels, w, h) = load_image(&self.root, path)?;
        let limit = device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > limit || h > limit {
            return Err(format!("invalid UI image dimensions {path}: {w}x{h}"));
        }
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(path),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &pixels,
        );
        let view = texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(path),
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
        });
        self.cache
            .insert(path.to_owned(), Image { bind, size: [w, h] });
        Ok([w, h])
    }

    /// Run after the world draw, before present. Geometry and scissor use
    /// physical target pixels, so desktop pointer coordinates must match.
    pub fn prewarm(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        commands: &[DrawCommand],
    ) -> Result<(), String> {
        for command in commands {
            match command {
                DrawCommand::Texture { source, .. } => {
                    self.image_size(device, queue, &source.path)?;
                }
                DrawCommand::Text { font, .. } => {
                    for (_, path) in &font.borrow().page_textures {
                        self.image_size(device, queue, path)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        commands: &[DrawCommand],
    ) -> Result<(), String> {
        if width == 0 || height == 0 || commands.is_empty() {
            return Ok(());
        }
        let viewport = [width as f32, height as f32];
        let mut vertices = Vec::new();
        let mut batches = Vec::new();
        for command in commands {
            match command {
                DrawCommand::Rect { rect, color, clip } => {
                    if let Some(clip) = scissor(*clip, width, height) {
                        quad(
                            &mut vertices,
                            &mut batches,
                            None,
                            clip,
                            viewport,
                            *rect,
                            [0.0; 4],
                            *color,
                            0.0,
                        );
                    }
                }
                DrawCommand::Texture {
                    rect,
                    color,
                    clip,
                    source,
                } => {
                    let Some(clip) = scissor(*clip, width, height) else {
                        continue;
                    };
                    let [w, h] = self
                        .image_size(device, queue, &source.path)?
                        .map(|v| v as f32);
                    let [x, y, rw, rh] = source.region.unwrap_or([0.0, 0.0, w, h]);
                    if x < 0.0 || y < 0.0 || rw <= 0.0 || rh <= 0.0 || x + rw > w || y + rh > h {
                        return Err(format!("invalid texture region {}", source.path));
                    }
                    quad(
                        &mut vertices,
                        &mut batches,
                        Some(&source.path),
                        clip,
                        viewport,
                        *rect,
                        [x / w, y / h, rw / w, rh / h],
                        *color,
                        1.0,
                    );
                }
                DrawCommand::Text {
                    position,
                    text,
                    font,
                    color,
                    scale,
                    clip,
                } => {
                    let Some(clip) = scissor(*clip, width, height) else {
                        continue;
                    };
                    if !scale.is_finite() || *scale <= 0.0 {
                        continue;
                    }
                    let font = font.borrow();
                    if font.is_sdf() {
                        return Err("not ported: SDF Lua UI font rendering".into());
                    }
                    let mut pen = position[0];
                    let mut top = position[1];
                    let mut previous: Option<usize> = None;
                    for &unit in text {
                        if unit == 10 {
                            pen = position[0];
                            top += font.get_line_height() as f32 * scale;
                            previous = None;
                            continue;
                        }
                        let Some(glyph) = font.chars.get(unit as usize).and_then(Option::as_deref)
                        else {
                            continue;
                        };
                        if let Some(last) = previous {
                            pen += font.chars[last]
                                .as_ref()
                                .map_or(0, |g| g.get_kerning(glyph.id))
                                as f32
                                * scale;
                        }
                        if glyph.width > 0 && glyph.height > 0 && unit != 32 {
                            let path = font
                                .page_textures
                                .iter()
                                .find(|(id, _)| *id == glyph.page)
                                .map(|(_, p)| p.as_str())
                                .ok_or_else(|| format!("missing font page {}", glyph.page))?;
                            let [w, h] = self.image_size(device, queue, path)?.map(|v| v as f32);
                            let (gx, gy, gw, gh) = (
                                glyph.x as f32,
                                glyph.y as f32,
                                glyph.width as f32,
                                glyph.height as f32,
                            );
                            quad(
                                &mut vertices,
                                &mut batches,
                                Some(path),
                                clip,
                                viewport,
                                [
                                    pen + glyph.xoffset as f32 * scale,
                                    top + glyph.yoffset as f32 * scale,
                                    gw * scale,
                                    gh * scale,
                                ],
                                [gx / w, gy / h, gw / w, gh / h],
                                *color,
                                2.0,
                            );
                        }
                        pen += glyph.xadvance as f32 * scale;
                        previous = Some(unit as usize);
                    }
                }
            }
        }
        if vertices.is_empty() {
            return Ok(());
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Lua UI vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Lua UI"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_vertex_buffer(0, buffer.slice(..));
            for batch in &batches {
                let [x, y, w, h] = batch.clip;
                pass.set_scissor_rect(x, y, w, h);
                if let Some(path) = &batch.texture {
                    let image = self
                        .cache
                        .get(path)
                        .ok_or_else(|| format!("missing cached UI image {path}"))?;
                    pass.set_pipeline(&self.image);
                    pass.set_bind_group(0, &image.bind, &[]);
                } else {
                    pass.set_pipeline(&self.solid);
                }
                pass.draw(batch.start..batch.end, 0..1);
            }
        }
        queue.submit([encoder.finish()]);
        Ok(())
    }
}
