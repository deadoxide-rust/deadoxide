//! The view-cone shadow of `zombie.vispoly.VisibilityPolygon2` (`Drawer.renderNew`) on the GPU.
//!
//! The geometry comes from `zomboid_scene::cutaway_view::VisionShadow` (the ported `calculateVisibilityPolygonNew`). Like the
//! original, every vertex is projected through the camera with the player's level (`PolygonData.addVertex`:
//! `XToScreenExact`, `YToScreenExact`) and gets the depth `IsoDepthHelper.getSquareDepthData(...).depthStart - 0.0001`
//! (the vertex shader subtracts another 0.0001). The triangles are rendered into a depth texture, then one full-screen quad
//! blends black over the scene where that depth passes the world depth test, with alpha `0.022 * viewConeOpacity`
//! (`visibilityBlur.frag`: `BASE_OPACITY * opacityScale`; the blur loop of that shader reads the alpha of an R8 texture, which
//! is 1 everywhere, so the quad's alpha is that constant).
//!
//! PLACEHOLDER: the original draws the polygons into a half-resolution target and samples its depth with the blur quad (here
//! full resolution, no filtering); it draws the shadow inside the translucent-object loop at the player's level (here after
//! the translucent floors).
use wgpu::util::DeviceExt as _;

use zomboid_scene::cutaway_view::VisionShadow;

/// `visibilityBlur.frag` `BASE_OPACITY`
pub const BASE_OPACITY: f32 = 0.022;
/// `PerformanceSettings.viewConeOpacity` default
pub const DEFAULT_VIEW_CONE_OPACITY: i32 = 3;

/// `IsoDepthHelper.getSquareDepthData(centre, x, y, z).depthStart` for a float position: the same formula as
/// `square_depth` of `world_depth.wgsl` (`centre` is the camera character's tile position).
pub fn polygon_depth(centre: [f32; 2], x: f32, y: f32, z: f32) -> f32 {
    let origin = [(centre[0] / 8.0).floor(), (centre[1] / 8.0).floor()];
    let chunk = [(x / 8.0).floor(), (y / 8.0).floor()];
    let min_level = (z / 2.0).floor() * 2.0;
    let idx = [
        (origin[0] + 10.0 - chunk[0]) * 8.0,
        (origin[1] + 10.0 - chunk[1]) * 8.0,
    ];
    let start = (idx[0] + idx[1]) / 8.0 / 40.0 * 0.46187335 - min_level * 0.0028867084;
    let local = [8.0 - (x - chunk[0] * 8.0), 8.0 - (y - chunk[1] * 8.0)];
    start + ((local[0] + local[1]) / 16.0 * 0.023093667 + (2.0 - (z - min_level)) * 0.0028867084)
}

/// `PolygonData.addVertex` for every vertex of the shadow: world pixels and depth, three floats a vertex.
pub fn project(shadow: &VisionShadow, centre: [f32; 2]) -> Vec<f32> {
    let z = shadow.level as f32;
    let mut out = Vec::with_capacity(shadow.verts.len());
    for v in shadow.verts.as_chunks::<3>().0 {
        let p = zomboid_scene::scene::iso(v[0], v[1], shadow.level);
        // addVertex: the depth of the vertex's square, then `+ -1.0E-4F`; the vertex shader takes 1.0E-4 off again
        let d = polygon_depth(centre, v[0], v[1], z) - 1.0e-4 - 1.0e-4;
        out.extend_from_slice(&[p[0], p[1], d]);
    }
    out
}

struct Target {
    size: (u32, u32),
    view: wgpu::TextureView,
    _texture: wgpu::Texture,
}

pub struct VisionShadowRenderer {
    uniform: wgpu::Buffer,
    poly_layout: wgpu::BindGroupLayout,
    blit_layout: wgpu::BindGroupLayout,
    poly_bind: wgpu::BindGroup,
    poly: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    vertices: Option<wgpu::Buffer>,
    target: Option<Target>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    center: [f32; 2],
    scale: [f32; 2],
    colour: [f32; 4],
}

impl VisionShadowRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vision shadow"),
            source: wgpu::ShaderSource::Wgsl(include_str!("vision_shadow.wgsl").into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vision shadow uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_entry = |visibility| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let poly_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vision shadow polygons"),
            entries: &[uniform_entry(wgpu::ShaderStages::VERTEX)],
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vision shadow blit"),
            entries: &[
                uniform_entry(wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let poly_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vision shadow polygons"),
            layout: &poly_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let layout_of = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let poly_pl = layout_of(&poly_layout);
        let blit_pl = layout_of(&blit_layout);
        let attrs = wgpu::vertex_attr_array![0 => Float32x3];
        let poly = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vision shadow polygons"),
            layout: Some(&poly_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_poly"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_poly"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            // glDisable(GL_CULL_FACE)
            primitive: wgpu::PrimitiveState {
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
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("vision shadow blit"),
            layout: Some(&blit_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_full"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            // glDepthFunc(GL_LEQUAL) against the world's depth; glDepthMask(false)
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            uniform,
            poly_layout,
            blit_layout,
            poly_bind,
            poly,
            blit,
            vertices: None,
            target: None,
        }
    }

    /// Draw the shadow over `color`, tested against the world's `world_depth` (`Depth32Float`). `centre` is the camera
    /// character's tile position, `view_cone_opacity` is `PerformanceSettings.viewConeOpacity` (0 draws nothing).
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        world_depth: &wgpu::TextureView,
        size: (u32, u32),
        camera_center: [f32; 2],
        zoom: f32,
        centre: [f32; 2],
        shadow: &VisionShadow,
        view_cone_opacity: i32,
    ) {
        let verts = project(shadow, centre);
        if verts.is_empty() || view_cone_opacity <= 0 {
            return;
        }
        let u = Uniform {
            center: camera_center,
            scale: [2.0 * zoom / size.0 as f32, 2.0 * zoom / size.1 as f32],
            colour: [0.0, 0.0, 0.0, BASE_OPACITY * view_cone_opacity as f32],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("vision shadow depth"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.target = Some(Target {
                size,
                view: tex.create_view(&Default::default()),
                _texture: tex,
            });
        }
        let Some(target) = self.target.as_ref() else {
            return;
        };
        self.vertices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vision shadow vertices"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
        let Some(vertices) = self.vertices.as_ref() else {
            return;
        };
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vision shadow polygons"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.poly);
            pass.set_bind_group(0, &self.poly_bind, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..(verts.len() / 3) as u32, 0..1);
        }
        let blit_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vision shadow blit"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&target.view),
                },
            ],
        });
        let _ = &self.poly_layout;
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("vision shadow blit"),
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
                view: world_depth,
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
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &blit_bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The depth of a position is the one `world_depth.wgsl` gives a sprite anchored there: nearer squares (larger x + y,
    /// toward the camera) are smaller, the level adds below. Independent values from the IsoDepthHelper constants.
    #[test]
    fn depth_grows_away_from_the_camera_and_falls_with_the_level() {
        let centre = [100.5, 100.5];
        let near = polygon_depth(centre, 104.0, 104.0, 0.0);
        let far = polygon_depth(centre, 96.0, 96.0, 0.0);
        assert!(far > near, "{far} {near}");
        // one level up (z 0 -> 1) lowers the depth by LEVEL_DEPTH = 0.0028867084 within a level pair
        let up = polygon_depth(centre, 100.0, 100.0, 1.0);
        let down = polygon_depth(centre, 100.0, 100.0, 0.0);
        assert!((down - up - 0.0028867084).abs() < 1e-6);
        // inside one chunk a step of 8 squares along x changes it by CHUNK_DEPTH / 2 (the local part, (8 - x) / 16)
        let a = polygon_depth(centre, 97.0, 100.0, 0.0);
        let b = polygon_depth(centre, 98.0, 100.0, 0.0);
        assert!((a - b - 0.023093667 / 16.0).abs() < 1e-6);
    }

    #[test]
    fn projection_keeps_three_floats_a_vertex_and_the_level_in_y() {
        let shadow = VisionShadow {
            verts: std::sync::Arc::new(vec![10.0, 12.0, 0.0, 11.0, 12.0, 1.0]),
            level: 1,
        };
        let v = project(&shadow, [10.0, 12.0]);
        assert_eq!(v.len(), 6);
        // iso(): x = (gx - gy) * 64, y = (gx + gy) * 32 - level * 192
        assert_eq!([v[0], v[1]], [-128.0, 704.0 - 192.0]);
        assert_eq!([v[3], v[4]], [-64.0, 736.0 - 192.0]);
    }
}
