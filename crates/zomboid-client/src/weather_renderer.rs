//! The weather of the live climate drawn over the world: ImprovedFog after the translucent objects
//! (FBORenderCell.renderFog), the flames, the flies and the rain splashes before it, then the rain, the snow and the clouds
//! of IsoWeatherFX through the mask of WeatherFxMask (IsoWorld.renderWeatherFX). The state is ported in the engine; this is its GPU side.
//!
//! PLACEHOLDER: the mask is the floors and whole walls of the player's building as flat shapes (the original draws the
//! mask sprites with their cutaways, the doors, and the objects and characters at openings; rooms the player built
//! (`IWorldRegion.isFogMask`) are not masked); overlapping particles blend one by one, not in a buffer of their own;
//! the splashes of the levels over a player indoors are left out instead of asking the cutaway; the random draws come
//! from the client's generator, not from the one the simulation uses.
use std::collections::HashMap;
use std::path::Path;

use wgpu::util::DeviceExt as _;
use zomboid_content::atlas::{decode_png, PackPageCatalog, PageId};
use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare as _;
use zomboid_engine::zombie::iso::rain_splash::RainSplashes;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::weather::climate_manager::{self as climate, ClimateManager};
use zomboid_engine::zombie::iso::weather::fog::improved_fog::{
    FogCamera, FogClimate, FogPlayer, ImprovedFog,
};
use zomboid_engine::zombie::iso::weather::fx::iso_weather_fx::{
    FxCamera, FxFrame, FxTexture, IsoWeatherFx, FOG_ID,
};
use zomboid_scene::cutaway_view::LightMap;
use zomboid_scene::scene::{iso, Scene};

use crate::vision_shadow::polygon_depth;

/// The options screen and the sandbox, as far as the weather reads them.
#[derive(Clone, Copy, Debug)]
pub struct WeatherOptions {
    /// `PerformanceSettings.fogQuality`
    pub fog_quality: i32,
    /// `Core.getOptionRenderPrecipitation`
    pub render_precipitation: i32,
    /// `Core.getOptionPrecipitationSpeedMultiplier`
    pub precipitation_speed: f32,
    /// `PerformanceSettings.getLockFPS`
    pub lock_fps: i32,
}

impl Default for WeatherOptions {
    fn default() -> Self {
        WeatherOptions {
            fog_quality: 0,
            render_precipitation: 1,
            precipitation_speed: 1.0,
            lock_fps: 60,
        }
    }
}

/// What the frame is drawn with.
pub struct WeatherView<'a> {
    pub size: (u32, u32),
    /// The camera's centre in world pixels and the display pixels per world pixel.
    pub center: [f32; 2],
    pub zoom: f32,
    /// The camera character.
    pub player: [f32; 3],
    pub scene: &'a Scene,
    pub lights: Option<&'a LightMap>,
    /// `DesaturationVal` of the screen pass, when there is one
    pub desaturation: Option<f32>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    screen: [f32; 4],
    texture_info: [f32; 4],
    world_offset: [f32; 4],
    scaling: [f32; 4],
    color: [f32; 4],
    param: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    depth: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FogInstance {
    rect: [f32; 4],
    info: [f32; 4],
}

/// A texture of a frame: its bind group, the part of the page it is and its size in pixels.
#[derive(Clone, Copy)]
struct Part {
    page: usize,
    uv: [f32; 4],
    size: (i32, i32),
}

pub struct Weather {
    fx: IsoWeatherFx,
    fog: ImprovedFog,
    rand: RandAbstract<Random>,
    splashes: HashMap<(i32, i32, i32), RainSplashes>,
    pub options: WeatherOptions,
    /// `SandboxOptions.maxFogIntensity`, `maxRainFxIntensity`
    max_fog: i32,
    max_rain_fx: i32,
    started: bool,
    paused: bool,
    /// `RainManager.rainIntensity`
    rain: f32,
    /// `PlayerCamera.rightClickX`, `rightClickY`
    pub right_click: [f32; 2],
    /// the camera character and its square, from the last frame drawn
    square: (i32, i32),
    player: FogPlayer,
    indoors: bool,
    has_mask: bool,
    pages: Vec<wgpu::BindGroup>,
    parts: HashMap<FxTexture, Part>,
    splash_parts: Vec<Part>,
    flames: FlameParts,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    noise: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    quads: wgpu::RenderPipeline,
    splash: wgpu::RenderPipeline,
    fog_pipeline: wgpu::RenderPipeline,
    mask_pipeline: wgpu::RenderPipeline,
    mask: Option<((u32, u32), wgpu::TextureView)>,
}

/// A texture of the pack or of a loose file, as the shader takes it.
fn upload_page(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (layout, sampler): (&wgpu::BindGroupLayout, &wgpu::Sampler),
    rgba: &[u8],
    (width, height): (u32, u32),
) -> wgpu::BindGroup {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("weather texture"),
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
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("weather texture"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// A frame of Fire_0N or Smoke_0N, or the sheet of CorpseFlies: its page, coordinates, trim (offset and whole size) and
/// size.
#[derive(Clone, Copy)]
struct FlamePart {
    part: Part,
    trim: (i32, i32, i32, i32),
}

/// The textures of the flames and the flies, read when the first one is seen.
#[derive(Default)]
struct FlameParts {
    /// by `Flame.fire`, `kind`, `frame`; None: the pack has none
    parts: HashMap<(bool, u8, u8), Option<FlamePart>>,
    known: HashMap<PageId, usize>,
    flies: Option<Option<Part>>,
    /// CorpseFlies.counter and frame
    since: Option<std::time::Instant>,
}

impl Weather {
    /// zombie.iso.weather.fx.IsoWeatherFX.init with the textures of the player's install. `catalog`: the texture packs.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        root: &Path,
        catalog: &PackPageCatalog,
        (max_fog, max_rain_fx): (i32, i32),
    ) -> Result<Self, String> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weather"),
            source: wgpu::ShaderSource::Wgsl(include_str!("weather_renderer.wgsl").into()),
        });
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("weather frame"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1),
            ],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("weather texture"),
            entries: &[
                texture_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weather"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let upload = |rgba: &[u8], width: u32, height: u32| {
            upload_page(
                device,
                queue,
                (&texture_layout, &sampler),
                rgba,
                (width, height),
            )
        };

        let mut pages = Vec::new();
        let mut known: HashMap<PageId, usize> = HashMap::new();
        let mut from_pack = |name: &str, pages: &mut Vec<wgpu::BindGroup>| {
            let sprite = catalog
                .resolve(name)
                .ok_or_else(|| format!("no texture {name}"))?;
            let info = catalog.page(&sprite.page).ok_or("unknown texture page")?;
            let uv = sprite.uv(info.width, info.height)?;
            let page = match known.get(&sprite.page) {
                Some(&p) => p,
                None => {
                    let source = catalog.decode(&sprite.page)?;
                    pages.push(upload(&source.rgba, source.width, source.height));
                    known.insert(sprite.page.clone(), pages.len() - 1);
                    pages.len() - 1
                }
            };
            Ok::<_, String>(Part {
                page,
                uv,
                size: (sprite.tile.w, sprite.tile.h),
            })
        };
        let mut parts = HashMap::new();
        for i in 0..6 {
            let part = from_pack(&format!("clouds_{i}"), &mut pages)?;
            parts.insert(FxTexture::Cloud(i), part);
            let part = from_pack(&format!("fog_{i}"), &mut pages)?;
            parts.insert(FxTexture::Fog(i), part);
        }
        for i in 0..3 {
            let part = from_pack(&format!("snow_{}", i + 1), &mut pages)?;
            parts.insert(FxTexture::Snow(i), part);
        }
        let mut splash_parts = Vec::new();
        for i in 0..4 {
            splash_parts.push(from_pack(&format!("RainSplash_00_{i}"), &mut pages)?);
        }
        let loose = |name: &str| {
            let path = root.join("media/textures/weather").join(name);
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            decode_png(&bytes)
        };
        for (texture, name) in [
            (FxTexture::FogWhite, "fogwhite_tex.png"),
            (FxTexture::FogCircle, "fogcircle_tex.png"),
        ] {
            let (rgba, w, h) = loose(name)?;
            pages.push(upload(&rgba, w, h));
            let part = Part {
                page: pages.len() - 1,
                uv: [0.0, 0.0, 1.0, 1.0],
                size: (w as i32, h as i32),
            };
            parts.insert(texture, part);
        }
        let (rgba, w, h) = loose("fognew/fog_noise.png")?;
        let noise = upload(&rgba, w, h);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weather"),
            bind_group_layouts: &[Some(&layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let mask_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weather mask"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let quad_attrs =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32];
        let fog_attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
        let quad_buffer = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &quad_attrs,
        };
        let fog_buffer = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<FogInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &fog_attrs,
        };
        // `depth`: the test against the world's depth (never written); None: a target without depth, the mask
        let pipeline = |vs, fs, buffer, strip, depth: Option<wgpu::CompareFunction>| {
            let (format, blend) = match depth {
                // glBlendFunc(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA)
                Some(_) => (format, Some(wgpu::BlendState::ALPHA_BLENDING)),
                None => (wgpu::TextureFormat::R8Unorm, None),
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(if depth.is_some() {
                    &pipeline_layout
                } else {
                    &mask_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(buffer)],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: depth.map(|compare| wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::CompareFunction as Compare;
        let quads = pipeline(
            "vs_quad",
            "fs_quad",
            quad_buffer.clone(),
            false,
            Some(Compare::Always),
        );
        // glDepthFunc(GL_LEQUAL)
        let splash = pipeline(
            "vs_quad",
            "fs_splash",
            quad_buffer.clone(),
            false,
            Some(Compare::LessEqual),
        );
        // glDepthFunc(GL_LESS)
        let fog_pipeline = pipeline("vs_fog", "fs_fog", fog_buffer, true, Some(Compare::Less));
        let mask_pipeline = pipeline("vs_quad", "fs_mask", quad_buffer, false, None);

        let mut rand = RandAbstract::new(Random::new(
            zomboid_engine::zombie::core::random::pz_seed_generator::seed(12345),
        ));
        let fx = IsoWeatherFx::new(|t| parts.get(&t).map_or((1, 1), |p| p.size), &mut rand);
        Ok(Weather {
            fx,
            fog: ImprovedFog::default(),
            rand,
            splashes: HashMap::new(),
            options: WeatherOptions::default(),
            max_fog,
            max_rain_fx,
            started: false,
            paused: false,
            rain: 0.0,
            right_click: [0.0; 2],
            square: (0, 0),
            player: FogPlayer {
                in_vehicle: false,
                in_a_room: false,
                storm: false,
            },
            indoors: false,
            has_mask: false,
            pages,
            parts,
            splash_parts,
            flames: FlameParts::default(),
            texture_layout,
            sampler,
            noise,
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("weather uniform"),
                size: std::mem::size_of::<Uniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            layout,
            quads,
            splash,
            fog_pipeline,
            mask_pipeline,
            mask: None,
        })
    }

    /// Where the camera character stood in the last frame drawn.
    pub fn player_square(&self) -> (i32, i32) {
        self.square
    }

    /// One frame of the weather: zombie.iso.weather.ClimateManager.updateFx on the climate's ticks, then
    /// ImprovedFog.update and IsoWeatherFX.update. `multiplier`: GameTime.getMultiplier, None while the game is paused.
    /// `zoom`: Core.getZoom.
    pub fn update(&mut self, cm: &ClimateManager, multiplier: Option<f32>, zoom: f32) {
        let float = |id| cm.get_climate_float(id).get_final_value();
        let fog = FogClimate::of(cm);
        let period = &cm.weather_period;
        self.player.storm =
            period.is_running && (period.is_tropical_storm || period.is_thunder_storm);
        // RainManager.Update
        self.rain = if cm.is_raining() {
            float(climate::FLOAT_PRECIPITATION_INTENSITY)
        } else {
            0.0
        };
        self.paused = multiplier.is_none();
        if !self.started {
            self.fog.init(fog.fog_intensity);
        }
        if !self.started || cm.tick_is_climate_tick {
            self.started = true;
            let fx = &mut self.fx;
            fx.set_precipitation_intensity(
                float(climate::FLOAT_PRECIPITATION_INTENSITY),
                self.max_rain_fx,
            );
            fx.set_wind_intensity(float(climate::FLOAT_WIND_INTENSITY));
            let wind = cm.wind_tick_final as f32;
            fx.set_wind_precip_intensity(wind * wind);
            fx.set_wind_angle_intensity(float(climate::FLOAT_WIND_ANGLE_INTENSITY));
            fx.set_fog_intensity(float(climate::FLOAT_FOG_INTENSITY), self.max_fog);
            fx.set_cloud_intensity(float(climate::FLOAT_CLOUD_INTENSITY));
            fx.set_precipitation_is_snow(cm.get_climate_bool(climate::BOOL_IS_SNOW).final_value);
        }
        let Some(multiplier) = multiplier else {
            return;
        };
        self.fog.update(&fog, multiplier, self.options.fog_quality);
        let frame = FxFrame {
            multiplier,
            player_indoors: self.indoors,
            has_mask_to_draw: self.has_mask,
            zoom,
            zoom_enabled: true,
            precipitation_speed: self.options.precipitation_speed,
        };
        self.fx.update(&frame, &mut self.rand);
    }

    /// The splashes, the fog and the particles of the frame over `color`, against the world's `depth`.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        enc: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        view: &WeatherView,
    ) {
        let [px, py, pz] = view.player;
        let at = (px.floor() as i32, py.floor() as i32, pz.floor() as i32);
        self.square = (at.0, at.1);
        let square = view
            .scene
            .state
            .as_ref()
            .and_then(|st| st.get_grid_square(at.0, at.1, at.2));
        let exterior = square.is_none_or(|q| q.has(IsoFlagType::exterior));
        let building = view.scene.building_at(at);
        self.player.in_a_room = square.is_some_and(|q| q.room.is_some());
        self.indoors = !exterior;
        // PlayerFxMask.initMask
        self.has_mask = square.is_some() && (building.is_some() || !exterior);

        let offscreen = (
            (view.size.0 as f32 / view.zoom) as i32,
            (view.size.1 as f32 / view.zoom) as i32,
        );
        let off = [
            view.center[0] - view.size.0 as f32 * 0.5 / view.zoom,
            view.center[1] - view.size.1 as f32 * 0.5 / view.zoom,
        ];
        // FBORenderCell.renderAnimatedAttachments and renderFlies, before the splashes
        let mut splashes = self.flame_quads(view, off, offscreen, at.2);
        splashes.extend(self.splash_quads(view, off, offscreen, at.2));
        // FBORenderCell.renderFog, WeatherFxMask.renderFxMask: nothing below the ground
        let below = pz < 0.0;
        let fog = if below {
            Vec::new()
        } else {
            self.fog_quads(view, off, offscreen)
        };
        let mut batches = Vec::new();
        if !below {
            self.particle_quads(off, offscreen, view, &mut batches);
        }
        if splashes.is_empty() && fog.is_empty() && batches.is_empty() {
            return;
        }

        let (circle_alpha, circle_rad) = self.fog.alpha_circle(&self.player);
        let [r, g, b] = self.fog.color;
        let screen_pass = view.desaturation.map_or(0.0, |d| 1.0 + d);
        let u = Uniform {
            screen: [
                offscreen.0 as f32,
                offscreen.1 as f32,
                1.0 / view.zoom,
                screen_pass,
            ],
            texture_info: [
                self.fog.octaves,
                self.fog.base_alpha,
                2.0,
                f32::from(u8::from(self.has_mask)),
            ],
            world_offset: [off[0], off[1], self.right_click[0], self.right_click[1]],
            scaling: [self.fog.scaling_x, self.fog.scaling_y, 0.0, 0.0],
            color: [r, g, b, 1.0],
            param: [
                self.fog.top_alpha_height,
                self.fog.bottom_alpha_height,
                circle_alpha,
                circle_rad,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let frame_bind = self.frame_mask(device, enc, view, off, at.2, building);

        let vertex_buffer = |bytes: &[u8]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weather vertices"),
                contents: bytes,
                usage: wgpu::BufferUsages::VERTEX,
            })
        };
        // the quads of all batches in one buffer: (pipeline, page, vertices)
        let mut verts: Vec<Vertex> = Vec::new();
        let mut draws = Vec::new();
        let splash_draws = splashes.len();
        for (page, quads) in splashes.into_iter().chain(batches) {
            let start = verts.len() as u32;
            verts.extend(quads);
            draws.push((page, start..verts.len() as u32));
        }
        let quad_buffer = (!verts.is_empty()).then(|| vertex_buffer(bytemuck::cast_slice(&verts)));
        let fog_buffer = (!fog.is_empty()).then(|| vertex_buffer(bytemuck::cast_slice(&fog)));

        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("weather"),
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
        pass.set_bind_group(0, &frame_bind, &[]);
        let draw_quads = |pass: &mut wgpu::RenderPass, range: std::ops::Range<usize>| {
            let Some(buffer) = &quad_buffer else { return };
            pass.set_vertex_buffer(0, buffer.slice(..));
            for (page, vertices) in &draws[range] {
                pass.set_bind_group(1, &self.pages[*page], &[]);
                pass.draw(vertices.clone(), 0..1);
            }
        };
        pass.set_pipeline(&self.splash);
        draw_quads(&mut pass, 0..splash_draws);
        if let Some(buffer) = &fog_buffer {
            pass.set_pipeline(&self.fog_pipeline);
            pass.set_bind_group(1, &self.noise, &[]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..4, 0..fog.len() as u32);
        }
        pass.set_pipeline(&self.quads);
        draw_quads(&mut pass, splash_draws..draws.len());
    }

    /// The fog's rectangles over the loaded squares.
    fn fog_quads(&self, view: &WeatherView, off: [f32; 2], size: (i32, i32)) -> Vec<FogInstance> {
        let Some(st) = view.scene.state.as_ref() else {
            return Vec::new();
        };
        let cam = FogCamera {
            off_x: off[0],
            off_y: off[1],
            offscreen_width: size.0,
            offscreen_height: size.1,
        };
        let indoors = |x, y, z| {
            st.get_grid_square(x, y, z)
                .is_some_and(|q| !q.has(IsoFlagType::exterior) || q.room.is_some())
        };
        let centre = [view.player[0].floor(), view.player[1].floor()];
        let depth = |x: f32, y: f32, z: i32| polygon_depth(centre, x, y, z as f32);
        self.fog
            .rectangles(&cam, self.options.fog_quality, &self.player, indoors, depth)
            .into_iter()
            .map(|q| FogInstance {
                rect: q.rect,
                info: [q.offset, q.layer_alpha, q.depth_top, q.depth_bottom],
            })
            .collect()
    }

    /// The layers of IsoWeatherFX, one batch per texture page in the order drawn.
    fn particle_quads(
        &self,
        off: [f32; 2],
        size: (i32, i32),
        view: &WeatherView,
        out: &mut Vec<(usize, Vec<Vertex>)>,
    ) {
        let cam = FxCamera {
            off_x: off[0],
            off_y: off[1],
            offscreen_width: size.0,
            offscreen_height: size.1,
        };
        let o = &self.options;
        for id in self
            .fx
            .layers(self.has_mask, o.fog_quality, o.render_precipitation)
        {
            let mut quads = Vec::new();
            if id == FOG_ID {
                // renderFogCircle works in screen pixels
                let screen = (view.size.0 as i32, view.size.1 as i32);
                let zoom = 1.0 / view.zoom;
                let click = (self.right_click[0], self.right_click[1]);
                quads = self.fx.render_fog_circle(screen, zoom, click);
                for q in &mut quads {
                    q.corners = q.corners.map(|c| c.map(|v| v * zoom));
                }
            }
            quads.extend(self.fx.render(id, &cam));
            for q in quads {
                let Some(part) = self.parts.get(&q.texture) else {
                    continue;
                };
                if out.last().is_none_or(|(page, _)| *page != part.page) {
                    out.push((part.page, Vec::new()));
                }
                if let Some((_, batch)) = out.last_mut() {
                    batch.extend(quad(q.corners, part.uv, q.color, 0.0));
                }
            }
        }
    }

    /// The textures of the flames and flies of this frame that are not loaded yet.
    pub fn load_flames(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        root: &Path,
        catalog: &PackPageCatalog,
    ) {
        let missing: Vec<(bool, u8)> = crate::flames::with(|f| {
            let kinds = f.sprites.iter().map(|v| (v.fire, v.kind));
            kinds
                .filter(|&(fire, kind)| !self.flames.parts.contains_key(&(fire, kind, 0)))
                .collect()
        });
        for (fire, kind) in missing {
            for frame in 0..30 {
                let name = format!("{}_0{kind}_{frame}", if fire { "Fire" } else { "Smoke" });
                let part = self.flame_part(device, queue, catalog, &name);
                if let Err(e) = &part {
                    log::warn!("{name}: {e}");
                }
                self.flames.parts.insert((fire, kind, frame), part.ok());
            }
        }
        if self.flames.flies.is_none() && !crate::flames::flies().is_empty() {
            let path = root.join("media/textures/CorpseFlies.png");
            let read = std::fs::read(&path).map_err(|e| e.to_string());
            let part = read.and_then(|b| decode_png(&b)).map(|(rgba, w, h)| {
                let with = (&self.texture_layout, &self.sampler);
                self.pages
                    .push(upload_page(device, queue, with, &rgba, (w, h)));
                Part {
                    page: self.pages.len() - 1,
                    uv: [0.0, 0.0, 1.0, 1.0],
                    size: (w as i32, h as i32),
                }
            });
            if let Err(e) = &part {
                log::warn!("{}: {e}", path.display());
            }
            self.flames.flies = Some(part.ok());
        }
    }

    fn flame_part(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &PackPageCatalog,
        name: &str,
    ) -> Result<FlamePart, String> {
        let sprite = catalog.resolve(name).ok_or("no such texture")?;
        let info = catalog.page(&sprite.page).ok_or("unknown texture page")?;
        let uv = sprite.uv(info.width, info.height)?;
        let page = match self.flames.known.get(&sprite.page) {
            Some(&p) => p,
            None => {
                let source = catalog.decode(&sprite.page)?;
                let with = (&self.texture_layout, &self.sampler);
                let size = (source.width, source.height);
                self.pages
                    .push(upload_page(device, queue, with, &source.rgba, size));
                self.flames
                    .known
                    .insert(sprite.page.clone(), self.pages.len() - 1);
                self.pages.len() - 1
            }
        };
        let t = &sprite.tile;
        Ok(FlamePart {
            part: Part {
                page,
                uv,
                size: (t.w, t.h),
            },
            trim: (t.off_x, t.off_y, t.orig_w, t.orig_h),
        })
    }

    /// zombie.iso.fboRenderChunk.FBORenderCell.renderAnimatedAttachments, for what burns, and renderFlies.
    ///
    /// PLACEHOLDER: a flame has one depth, that of the middle of its square (the original spreads it over the square's
    /// box); the levels over a player indoors are left out instead of asking the cutaway.
    fn flame_quads(
        &mut self,
        view: &WeatherView,
        off: [f32; 2],
        size: (i32, i32),
        player_z: i32,
    ) -> Vec<(usize, Vec<Vertex>)> {
        let mut out: Vec<(usize, Vec<Vertex>)> = Vec::new();
        let centre = [view.player[0].floor(), view.player[1].floor()];
        let (width, height) = (size.0 as f32, size.1 as f32);
        let shown = |at: (i32, i32, i32)| {
            !(self.indoors && at.2 > player_z)
                && view
                    .lights
                    .and_then(|l| l.get(&at))
                    .is_none_or(|l| l.vis & 4 != 0)
        };
        let mut push = |page: usize, r: [f32; 4], uv, color, depth| {
            if r[2] < 0.0 || r[0] > width || r[3] < 0.0 || r[1] > height {
                return;
            }
            let corners = [[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]];
            // in order: a flame over the smoke of its fire
            match out.last_mut() {
                Some((p, batch)) if *p == page => batch.extend(quad(corners, uv, color, depth)),
                _ => out.push((page, quad(corners, uv, color, depth).to_vec())),
            }
        };
        crate::flames::with(|flames| {
            // from the back to the front, as the squares are drawn
            let mut order: Vec<_> = flames.sprites.iter().collect();
            order.sort_by_key(|f| (f.at.2, f.at.0 + f.at.1));
            for f in order.into_iter().filter(|f| shown(f.at)) {
                let part = self.flames.parts.get(&(f.fire, f.kind, f.frame));
                let Some(Some(p)) = part else { continue };
                let (x, y) = (f.at.0 as f32, f.at.1 as f32);
                let corner = iso(x, y, f.at.2);
                let corner = [corner[0] - off[0], corner[1] - off[1]];
                let light = view.lights.and_then(|l| l.get(&f.at));
                let [r, g, b] = match light {
                    Some(l) if !f.fire => l.light_info,
                    _ => [1.0; 3],
                };
                push(
                    p.part.page,
                    crate::flames::flame_rect(corner, f, p.trim, p.part.size),
                    p.part.uv,
                    [r, g, b, f.alpha],
                    polygon_depth(centre, x + 0.5, y + 0.5, f.at.2 as f32) - 5.0e-5,
                );
            }
        });
        let flies = crate::flames::flies();
        let Some(Some(sheet)) = self.flames.flies.filter(|_| !flies.is_empty()) else {
            return out;
        };
        // CorpseFlies.update: 20 frames a second of the real clock
        let since = *self
            .flames
            .since
            .get_or_insert_with(std::time::Instant::now);
        let frame = (since.elapsed().as_millis() / 50 % 56) as i32;
        for at in flies.into_iter().filter(|&at| shown(at)) {
            let (x, y) = (at.0 as f32, at.1 as f32);
            let p = iso(x + 0.5, y + 0.5, at.2);
            let (left, top) = (p[0] - off[0] - 64.0, p[1] - off[1] - 160.0);
            push(
                sheet.page,
                [left, top, left + 128.0, top + 128.0],
                crate::flames::flies_uv(frame, at, sheet.size),
                [1.0; 4],
                polygon_depth(centre, x + 0.75, y + 0.75, at.2 as f32 + 0.25),
            );
        }
        out
    }

    /// zombie.iso.fboRenderChunk.FBORenderCell.renderRainSplashes and IsoGridSquare.renderRainSplash.
    fn splash_quads(
        &mut self,
        view: &WeatherView,
        off: [f32; 2],
        size: (i32, i32),
        player_z: i32,
    ) -> Vec<(usize, Vec<Vertex>)> {
        let mut out: Vec<(usize, Vec<Vertex>)> = Vec::new();
        if self.rain <= 0.0 {
            self.splashes.clear();
            return out;
        }
        let Some(st) = view.scene.state.as_ref() else {
            return out;
        };
        let centre = [view.player[0].floor(), view.player[1].floor()];
        let (width, height) = (size.0 as f32, size.1 as f32);
        for z in 0..32 {
            if self.indoors && z > player_z {
                break;
            }
            let bounds = square_bounds(off, width, height, z);
            let chunks = bounds.map(|v| v.div_euclid(8));
            for wy in chunks[1]..=chunks[3] {
                for wx in chunks[0]..=chunks[2] {
                    let corner = iso((wx * 8) as f32, (wy * 8) as f32, z);
                    let (x, y) = (corner[0] - off[0], corner[1] - off[1]);
                    if x < -512.0 || x > width + 512.0 || y < -512.0 || y > height {
                        continue;
                    }
                    let Some(chunk) = st.chunk_at(wx, wy) else {
                        continue;
                    };
                    if !(0..64).any(|i| chunk.get_grid_square(i % 8, i / 8, z).is_some()) {
                        continue;
                    }
                    let level = self.splashes.entry((wx, wy, z)).or_default();
                    let fps = self.options.lock_fps.max(1);
                    level.update(self.rain, self.paused, fps, &mut self.rand);
                    let light = |x, y| {
                        view.lights
                            .and_then(|l| l.get(&(wx * 8 + x, wy * 8 + y, z)))
                    };
                    let wet = |x: i32, y: i32| {
                        light(x, y).is_none_or(|l| l.vis & 4 != 0)
                            && chunk.get_grid_square(x, y, z).is_some_and(|q| {
                                q.has(IsoFlagType::exterior)
                                    && !q.has(IsoFlagType::vegitation)
                                    && q.has(IsoFlagType::solidfloor)
                            })
                    };
                    let shown = |x, y| chunk.get_grid_square(x, y, z).is_some();
                    let (parts, rain) = (&self.splash_parts, self.rain);
                    level.render(&mut self.rand, shown, wet, |x, y, frame, at| {
                        let Some(part) = parts.get(frame as usize) else {
                            return;
                        };
                        let fx = (wx * 8 + x) as f32 + at[0];
                        let fy = (wy * 8 + y) as f32 + at[1];
                        let p = iso(fx, fy, z);
                        let sx = p[0] - off[0] - (part.size.0 / 2 * 2) as f32;
                        let sy = p[1] - off[1] - (part.size.1 / 2 * 2) as f32;
                        let ex = sx + (part.size.0 * 2) as f32;
                        let ey = sy + (part.size.1 * 2) as f32;
                        let l = light(x, y).map_or([1.0; 3], |l| l.light_info);
                        let color = [0.8 * l[0], 0.9 * l[1], l[2], 0.6 * rain];
                        let depth = polygon_depth(centre, fx + 0.1, fy + 0.1, z as f32);
                        let corners = [[sx, sy], [ex, sy], [ex, ey], [sx, ey]];
                        let quad = quad(corners, part.uv, color, depth);
                        match out.iter_mut().find(|(page, _)| *page == part.page) {
                            Some((_, batch)) => batch.extend(quad),
                            None => out.push((part.page, quad.to_vec())),
                        }
                    });
                }
            }
        }
        out
    }

    /// WeatherFxMask.drawFxMask: the player's building, where no weather is drawn.
    fn frame_mask(
        &mut self,
        device: &wgpu::Device,
        enc: &mut wgpu::CommandEncoder,
        view: &WeatherView,
        off: [f32; 2],
        z: i32,
        building: Option<usize>,
    ) -> wgpu::BindGroup {
        if self
            .mask
            .as_ref()
            .is_none_or(|(size, _)| *size != view.size)
        {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("weather mask"),
                size: wgpu::Extent3d {
                    width: view.size.0,
                    height: view.size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.mask = Some((view.size, texture.create_view(&Default::default())));
        }
        let empty = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weather mask, none"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let bind = |mask: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("weather frame"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(mask),
                    },
                ],
            })
        };
        let none = bind(&empty.create_view(&Default::default()));
        let Some((_, mask)) = self.mask.as_ref().filter(|_| self.has_mask) else {
            return none;
        };
        let verts = mask_quads(view, off, z, building);
        let buffer = (!verts.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weather mask"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weather mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: mask,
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
            if let Some(buffer) = &buffer {
                pass.set_pipeline(&self.mask_pipeline);
                pass.set_bind_group(0, &none, &[]);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..verts.len() as u32, 0..1);
            }
        }
        bind(mask)
    }
}

/// The squares under the offscreen buffer on a level: min x, min y, max x, max y.
fn square_bounds(off: [f32; 2], width: f32, height: f32, z: i32) -> [i32; 4] {
    let up = 3.0 * z as f32;
    let x = |sx: f32, sy: f32| ((sx + 2.0 * sy) / 128.0 + up).floor() as i32;
    let y = |sx: f32, sy: f32| ((sx - 2.0 * sy) / -128.0 + up).floor() as i32;
    let (x2, y2) = (off[0] + width, off[1] + height);
    [x(off[0], off[1]), y(x2, off[1]), x(x2, y2), y(off[0], y2)]
}

/// The two triangles of a quad given as top left, top right, bottom right, bottom left.
fn quad(corners: [[f32; 2]; 4], uv: [f32; 4], color: [f32; 4], depth: f32) -> [Vertex; 6] {
    let uvs = [
        [uv[0], uv[1]],
        [uv[2], uv[1]],
        [uv[2], uv[3]],
        [uv[0], uv[3]],
    ];
    [0, 1, 2, 0, 2, 3].map(|i| Vertex {
        pos: corners[i],
        uv: uvs[i],
        color,
        depth,
    })
}

/// zombie.iso.weather.fx.WeatherFxMask.addMaskLocation over the screen and the shapes drawFxMask draws for it: the floor
/// of a square of the building with its outer north and west walls, then the walls the squares outside have in front of it
/// taken out again.
fn mask_quads(view: &WeatherView, off: [f32; 2], z: i32, building: Option<usize>) -> Vec<Vertex> {
    let mut out = Vec::new();
    let (Some(building), Some(st)) = (building, view.scene.state.as_ref()) else {
        return out;
    };
    let own = |x: i32, y: i32, z: i32| view.scene.building_at((x, y, z)) == Some(building);
    // isInPlayerBuilding with isInteriorLocation
    let inside = |x: i32, y: i32| {
        let square = st.get_grid_square(x, y, z);
        if square.is_some_and(|q| q.has(IsoFlagType::solidfloor)) {
            return own(x, y, z);
        }
        for level in (0..=z).rev() {
            if let Some(q) = st.get_grid_square(x, y, level) {
                if own(x, y, level) {
                    return true;
                }
                if q.has(IsoFlagType::exterior) {
                    return false;
                }
            }
        }
        false
    };
    let at = |x: i32, y: i32, level: i32| {
        let p = iso(x as f32, y as f32, level);
        [p[0] - off[0], p[1] - off[1]]
    };
    let width = view.size.0 as f32 / view.zoom;
    let height = view.size.1 as f32 / view.zoom;
    let bounds = square_bounds(off, width, height, z);
    for y in bounds[1] - 1..=bounds[3] + 1 {
        for x in bounds[0] - 1..=bounds[2] + 1 {
            let p = at(x, y, z);
            // isOnScreen
            if p[0] + 64.0 <= 0.0
                || p[1] + 64.0 <= 0.0
                || p[0] - 64.0 >= width
                || p[1] - 192.0 >= height
            {
                continue;
            }
            let here = inside(x, y);
            let north = inside(x, y - 1) != here;
            let west = inside(x - 1, y) != here;
            let value = if here { 1.0 } else { 0.0 };
            let mut add = |corners| {
                out.extend(quad(corners, [0.0; 4], [value, value, value, 1.0], 0.0));
            };
            if here {
                add([p, at(x + 1, y, z), at(x + 1, y + 1, z), at(x, y + 1, z)]);
            }
            if north {
                let e = at(x + 1, y, z);
                add([at(x, y, z + 1), at(x + 1, y, z + 1), e, p]);
            }
            if west {
                let s = at(x, y + 1, z);
                add([at(x, y + 1, z + 1), at(x, y, z + 1), p, s]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_compiles() {
        let source = include_str!("weather_renderer.wgsl");
        let module = wgpu::naga::front::wgsl::parse_str(source).expect("weather shader");
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("weather shader");
    }

    /// The corners of the screen on a level are inside the bounds of its squares.
    #[test]
    fn bounds_hold_the_screen() {
        let off = [-3000.0, 9000.0];
        for z in [0, 3] {
            let b = square_bounds(off, 1920.0, 1080.0, z);
            let middle = [off[0] + 960.0, off[1] + 540.0];
            let x = (middle[0] + 2.0 * middle[1]) / 128.0 + 3.0 * z as f32;
            let y = (middle[0] - 2.0 * middle[1]) / -128.0 + 3.0 * z as f32;
            assert!((b[0] as f32) < x && x < b[2] as f32);
            assert!((b[1] as f32) < y && y < b[3] as f32);
        }
    }
}
