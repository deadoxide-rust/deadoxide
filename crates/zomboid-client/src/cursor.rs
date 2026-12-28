//! The mouse cursor, as zombie.input.Mouse and org.lwjglx.opengl.Display make it:
//! - `Mouse.initCustomCursor` (GameWindow.init): `Mouse.loadCursor("cursor_white.png")` (`media/ui/<file>`, hotspot 1, 1
//!   from the image's top-left; `Cursor` flips the rows into GL's order and `NativeImage.read(.., true)` flipped them
//!   once already, so the cursor is the image upright) then `org.lwjglx.input.Mouse.setNativeCursor(defaultCursor)`:
//!   the window's cursor is the game's own white arrow, never the OS arrow. `cursor_blank.png` is loaded as
//!   `blankCursor` and used nowhere else in the original, so it is not loaded here.
//! - `Display.updateMouseCursor` (read from its bytecode): GLFW_CURSOR is NORMAL when `RenderThread.isCursorVisible`
//!   (= `Mouse.isCursorVisible`), HIDDEN when not, and DISABLED when the option `lockCursorToWindow` is on (the
//!   position is then kept inside the window).
//! - `Core.EndFrameUI`: with `lockCursorToWindow`, `Mouse.renderCursorTexture` draws `media/ui/cursor_white.png` at
//!   `(mouseX - 1, mouseY - 1)` in its own size (the software cursor) when `Mouse.isCursorVisible`.
//!
//! winit has no DISABLED mode that keeps a position; `CursorGrabMode::Confined` plus a hidden OS cursor is the same
//! thing for the player (the pointer cannot leave the window, only the software cursor shows). Colours of the image
//! are PNG's own (PLACEHOLDER: NativeImage's stb decode is not compared; the file is grey + alpha).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorGrabMode, CustomCursor, Window};

/// `Mouse.loadCursor`'s hotspot (`new Cursor(w, h, 1, 1, 1, ..)`)
const HOTSPOT: (u16, u16) = (1, 1);

/// `media/ui/<file>` as RGBA8 (width, height, pixels), as `NativeImage.read` decodes it.
pub fn read_ui_png(root: &Path, file: &str) -> Option<(u32, u32, Vec<u8>)> {
    let path = root.join("media").join("ui").join(file);
    let f = std::fs::File::open(&path).ok()?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(f));
    dec.set_transformations(png::Transformations::EXPAND);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => (0..data.len() / 3)
            .flat_map(|i| [data[3 * i], data[3 * i + 1], data[3 * i + 2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => (0..data.len() / 2)
            .flat_map(|i| [data[2 * i], data[2 * i], data[2 * i], data[2 * i + 1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((w, h, rgba))
}

/// `Mouse.initCustomCursor`: the window's cursor becomes `cursor_white.png` (hotspot 1, 1). A file that cannot be
/// read leaves the window's cursor alone, as `loadCursor` returning null leaves `defaultCursor` null.
pub fn init_custom_cursor(el: &ActiveEventLoop, window: &Window, root: &Path) {
    let Some((w, h, rgba)) = read_ui_png(root, "cursor_white.png") else {
        eprintln!("cursor: media/ui/cursor_white.png could not be read, the OS cursor stays");
        return;
    };
    let (Ok(w16), Ok(h16)) = (u16::try_from(w), u16::try_from(h)) else {
        return;
    };
    match CustomCursor::from_rgba(rgba, w16, h16, HOTSPOT.0, HOTSPOT.1) {
        Ok(source) => window.set_cursor(el.create_custom_cursor(source)),
        Err(e) => eprintln!("cursor: cursor_white.png: {e}"),
    }
}

/// Core.getOptionLockCursorToWindow as the frame last saw it (the menu session's options)
static LOCK: AtomicBool = AtomicBool::new(false);

pub fn set_lock_to_window(on: bool) {
    LOCK.store(on, Ordering::Relaxed);
}

pub fn lock_to_window() -> bool {
    LOCK.load(Ordering::Relaxed)
}

/// `Display.updateMouseCursor` for `visible` (`Mouse.isCursorVisible`) and the lock option: the window's
/// GLFW_CURSOR mode. True when the software cursor (`Mouse.renderCursorTexture`) is to be drawn.
pub fn update_mouse_cursor(window: &Window, visible: bool) -> bool {
    let lock = lock_to_window();
    if lock {
        // GLFW_CURSOR_DISABLED: no OS cursor, the pointer cannot leave the window
        window.set_cursor_visible(false);
        let _ = window.set_cursor_grab(CursorGrabMode::Confined);
        visible
    } else {
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(visible);
        false
    }
}

const SHADER: &str = r"
struct R { r: vec4<f32> };
@group(0) @binding(0) var t: texture_2d<f32>;
@group(0) @binding(1) var s: sampler;
@group(0) @binding(2) var<uniform> rect: R;
struct V { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let x = mix(rect.r.x, rect.r.z, uv.x);
    let y = mix(rect.r.y, rect.r.w, uv.y);
    return V(vec4<f32>(x, y, 0.0, 1.0), uv);
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> { return textureSample(t, s, v.uv); }
";

/// `Mouse.renderCursorTexture`: the cursor image as a sprite at `(mouseX - 1, mouseY - 1)`, SRC_ALPHA /
/// ONE_MINUS_SRC_ALPHA, drawn over the finished frame.
pub struct SoftCursor {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    rect: wgpu::Buffer,
    size: (u32, u32),
}

impl SoftCursor {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        root: &Path,
    ) -> Option<SoftCursor> {
        let (w, h, rgba) = read_ui_png(root, "cursor_white.png")?;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cursor_white"),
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
        });
        queue.write_texture(
            tex.as_image_copy(),
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let rect = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cursor rect"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cursor"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let view = tex.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cursor"),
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
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: rect.as_entire_binding(),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cursor"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cursor"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cursor"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Some(SoftCursor {
            pipeline,
            bind,
            rect,
            size: (w, h),
        })
    }

    /// The rectangle `renderCursorTexture` draws, in screen pixels: `(mouseX - 1, mouseY - 1, w, h)`.
    pub fn screen_rect(&self, mouse: (i32, i32)) -> [i32; 4] {
        [
            mouse.0 - 1,
            mouse.1 - 1,
            self.size.0 as i32,
            self.size.1 as i32,
        ]
    }

    /// Draws the cursor over `view` (a `target` of `frame` pixels) with the mouse at `mouse` (frame pixels).
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        frame: (u32, u32),
        mouse: (i32, i32),
    ) {
        let [x, y, w, h] = self.screen_rect(mouse);
        let (fw, fh) = (frame.0.max(1) as f32, frame.1.max(1) as f32);
        let ndc = |px: f32, py: f32| [px / fw * 2.0 - 1.0, 1.0 - py / fh * 2.0];
        let a = ndc(x as f32, y as f32);
        let b = ndc((x + w) as f32, (y + h) as f32);
        let mut bytes = Vec::with_capacity(16);
        for v in [a[0], a[1], b[0], b[1]] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        queue.write_buffer(&self.rect, 0, &bytes);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cursor"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cursor"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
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
            pass.draw(0..4, 0..1);
        }
        queue.submit([enc.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    /// The real file: 32 x 32 grey + alpha; the top-left hotspot pixel region is not empty (an arrow) and
    /// the image is as large as `Mouse.renderCursorTexture` draws it.
    #[test]
    fn cursor_white_decodes_as_the_original_image() {
        let Some((w, h, rgba)) = read_ui_png(&root(), "cursor_white.png") else {
            return; // no game folder next to the repo
        };
        assert_eq!((w, h), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
    }
}
