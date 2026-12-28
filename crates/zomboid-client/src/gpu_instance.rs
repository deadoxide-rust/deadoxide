//! The wgpu instance of the client's devices. An instance of every backend loads the DX12 and OpenGL drivers too, over
//! 100 MB of private memory nothing uses once a Vulkan adapter is picked.
use std::sync::{Arc, OnceLock};
use winit::window::Window;

/// Vulkan only when a real GPU takes `window` (any surface without one), else every backend, as wgpu's default. The
/// first call decides for the process.
pub fn new(window: Option<&Arc<Window>>) -> wgpu::Instance {
    static BACKENDS: OnceLock<wgpu::Backends> = OnceLock::new();
    let make = |backends| {
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        })
    };
    make(*BACKENDS.get_or_init(|| {
        let vulkan = make(wgpu::Backends::VULKAN);
        if vulkan_serves(&vulkan, window) {
            wgpu::Backends::VULKAN
        } else {
            wgpu::Backends::default()
        }
    }))
}

fn vulkan_serves(vulkan: &wgpu::Instance, window: Option<&Arc<Window>>) -> bool {
    let surface = match window.map(|w| vulkan.create_surface(w.clone())) {
        Some(Err(_)) => return false,
        Some(Ok(s)) => Some(s),
        None => None,
    };
    let adapter = pollster::block_on(vulkan.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface.as_ref(),
        ..Default::default()
    }));
    adapter.is_ok_and(|a| {
        use wgpu::DeviceType::{DiscreteGpu, IntegratedGpu};
        matches!(a.get_info().device_type, DiscreteGpu | IntegratedGpu)
    })
}
