//! zombie.ui.Clock on the direct (`--save`) path, which has no menu session: the same ported `Clock` as the session
//! path (`menu.rs` `render_ingame_clock`), its sprites drawn by the GPU UI renderer over the scene's frame.
//! PLACEHOLDER: the Core options (clock size 2, 12 hour, format 1, Celsius) are the option defaults; the direct path
//! does not read options.ini.
use crate::session_ui::IngameStatus;
use std::cell::RefCell;
use std::path::Path;
use zomboid_engine::zombie::core::textures::texture::Textures;
use zomboid_engine::zombie::ui::clock::{Clock, ClockEnv, ClockState, ClockTextures};
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;
use zomboid_scene::ui_raster::ImageCache;

struct Overlay {
    gpu: crate::ui_gpu::UiGpu,
    textures: Textures,
    fs: ZomboidFileSystem,
    sprites: zomboid_engine::zombie::core::sprite_renderer::SpriteRenderer,
    cache: ImageCache,
    clock: Option<Clock>,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// Draws the clock into `view` (which already holds the scene) when the status has a worn clock.
pub fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    size: (u32, u32),
    root: &Path,
    status: &IngameStatus,
) {
    let Some(worn) = status.worn_clock else {
        return;
    };
    OVERLAY.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let Ok(fs) = ZomboidFileSystem::init_again(root) else {
                return;
            };
            *slot = Some(Overlay {
                gpu: crate::ui_gpu::UiGpu::new(device, queue),
                textures: Textures::new(root),
                fs,
                sprites: Default::default(),
                cache: ImageCache::with_root(root),
                clock: None,
            });
        }
        let Some(o) = slot.as_mut() else {
            return;
        };
        let clock_size = 2;
        let clock = o
            .clock
            .get_or_insert_with(|| Clock::for_screen(size.0 as i32, clock_size));
        clock.state = ClockState {
            visible: status.ui_visible,
            digital: worn.digital,
            is_alarm_set: worn.alarm_set,
            is_alarm_ringing: worn.ringing,
            has_clock_player: true,
        };
        clock.x = f64::from(size.0 as i32 - 166);
        let env = ClockEnv {
            option_clock_size: clock_size,
            option_clock_24_hour: false,
            option_clock_format: 1,
            option_temperature_celsius: true,
            time_of_day: status.time_of_day,
            day: status.day,
            month: status.month,
            air_temperature: status.air_temperature,
        };
        // the textures load asynchronously in the original: the first pass asks for them, then they are ready
        for _ in 0..2 {
            o.sprites.pre_populating();
            let mut tx = ClockTextures {
                textures: &mut o.textures,
                fs: &o.fs,
            };
            clock.render(&env, &mut tx, &mut o.sprites);
            o.textures.finish_loading();
        }
        o.gpu.load_existing = true;
        o.gpu.render(
            device,
            queue,
            view,
            size,
            &o.sprites.populating.main,
            &mut o.cache,
            &[],
        );
    });
}
