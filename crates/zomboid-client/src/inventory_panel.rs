//! Small diagnostic inventory overlay; the caller owns selection, input and transfer state.
//! The glyphs and metrics come from the installed game's English Medium bitmap font.
use std::path::Path;
use wgpu::util::DeviceExt;
use zomboid_engine::zombie::{
    core::fonts::angel_code_font::{AngelCodeFont, CharDef},
    zomboid_file_system::ZomboidFileSystem,
};

const SHADER: &str = r#"
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex fn vs_main(@location(0) position: vec2<f32>,
                   @location(1) uv: vec2<f32>,
                   @location(2) color: vec4<f32>) -> Output {
    return Output(vec4<f32>(position, 0.0, 1.0), uv, color);
}

@fragment fn fs_main(input: Output) -> @location(0) vec4<f32> {
    let glyph = textureSample(atlas, atlas_sampler, input.uv).a;
    // Negative UV is a solid rectangle, not a glyph.
    let coverage = select(glyph, 1.0, input.uv.x < 0.0);
    return vec4<f32>(input.color.rgb, input.color.a * coverage);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

fn quad(
    vertices: &mut Vec<Vertex>,
    viewport: [f32; 2],
    rect: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
) {
    let [x0, y0, x1, y1] = rect;
    let [u0, v0, u1, v1] = uv;
    for (x, y, u, v) in [
        (x0, y0, u0, v0),
        (x1, y0, u1, v0),
        (x0, y1, u0, v1),
        (x0, y1, u0, v1),
        (x1, y0, u1, v0),
        (x1, y1, u1, v1),
    ] {
        vertices.push(Vertex {
            position: [2.0 * x / viewport[0] - 1.0, 1.0 - 2.0 * y / viewport[1]],
            uv: [u, v],
            color,
        });
    }
}

pub struct InventoryPanel {
    font: AngelCodeFont,
    atlas_size: [f32; 2],
    bind: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

impl InventoryPanel {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        root: &Path,
    ) -> Result<Self, String> {
        let fs = ZomboidFileSystem::init_again(root)?;
        // media/fonts/EN/fonts.txt: Medium uses this one-page, non-SDF font.
        let font = AngelCodeFont::new(&fs, "media/fonts/zomboidMedium.fnt", None)?;
        let [(0, page)] = font.page_textures.as_slice() else {
            return Err("inventory overlay requires the one-page Medium bitmap font".into());
        };
        let path = fs.open_path(page);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (rgba, w, h) = zomboid_content::atlas::decode_png(&bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if w == 0
            || h == 0
            || w > device.limits().max_texture_dimension_2d
            || h > device.limits().max_texture_dimension_2d
        {
            return Err("invalid inventory font atlas size".into());
        }
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("inventory font atlas"),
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
            &rgba,
        );
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("inventory font bindings"),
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
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("inventory font bindings"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("inventory panel"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("inventory panel"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("inventory panel"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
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
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            font,
            atlas_size: [w as f32, h as f32],
            bind,
            pipeline,
        })
    }

    fn glyph(&self, unit: u16) -> Option<&CharDef> {
        self.font
            .chars
            .get(unit as usize)
            .and_then(Option::as_deref)
            .or_else(|| {
                self.font
                    .chars
                    .get(b'?' as usize)
                    .and_then(Option::as_deref)
            })
    }

    /// Draw after the world pass, before presenting. Empty lines or tiny targets are a no-op.
    /// The caller supplies already paginated rows (one string per row); long rows are clipped.
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        width: u32,
        height: u32,
        lines: &[String],
    ) {
        const MARGIN: u32 = 12;
        const PAD: u32 = 12;
        if lines.is_empty() || width <= 2 * (MARGIN + PAD) || height <= 2 * (MARGIN + PAD) {
            return;
        }
        let row_height = self.font.get_line_height().max(23) as u32 + 3;
        let visible = lines
            .len()
            .min(((height - 2 * (MARGIN + PAD)) / row_height) as usize);
        if visible == 0 {
            return;
        }
        let panel_width = (width - 2 * MARGIN).min(720);
        let panel_height = 2 * PAD + visible as u32 * row_height;
        let viewport = [width as f32, height as f32];
        let x = MARGIN as f32;
        let y = MARGIN as f32;
        let mut vertices = Vec::new();
        quad(
            &mut vertices,
            viewport,
            [x, y, x + panel_width as f32, y + panel_height as f32],
            [-1.0; 4],
            [0.025, 0.03, 0.04, 0.94],
        );
        quad(
            &mut vertices,
            viewport,
            [x, y, x + panel_width as f32, y + 2.0],
            [-1.0; 4],
            [0.35, 0.42, 0.5, 1.0],
        );
        let right = x + (panel_width - PAD) as f32;
        for (row, line) in lines[..visible].iter().enumerate() {
            let mut pen = x + PAD as f32;
            let top = y + PAD as f32 + row as f32 * row_height as f32;
            let mut previous: Option<&CharDef> = None;
            for unit in line.encode_utf16() {
                if unit == 10 || unit == 13 {
                    break;
                }
                let Some(glyph) = self.glyph(unit) else {
                    continue;
                };
                if let Some(last) = previous {
                    pen += last.get_kerning(glyph.id) as f32;
                }
                let gx = pen + glyph.xoffset as f32;
                let gy = top + glyph.yoffset as f32;
                let end = gx + glyph.width as f32;
                if end > right {
                    break;
                }
                if glyph.width > 0 && glyph.height > 0 && glyph.page == 0 && unit != 32 {
                    let [aw, ah] = self.atlas_size;
                    quad(
                        &mut vertices,
                        viewport,
                        [gx, gy, end, gy + glyph.height as f32],
                        [
                            glyph.x as f32 / aw,
                            glyph.y as f32 / ah,
                            (glyph.x as f32 + glyph.width as f32) / aw,
                            (glyph.y as f32 + glyph.height as f32) / ah,
                        ],
                        [0.94, 0.95, 0.97, 1.0],
                    );
                }
                pen += glyph.xadvance as f32;
                previous = Some(glyph);
            }
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("inventory panel vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("inventory panel"),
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_scissor_rect(MARGIN, MARGIN, panel_width, panel_height);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        queue.submit([encoder.finish()]);
    }
}
