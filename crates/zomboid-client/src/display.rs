//! The window the original makes for the menu: zombie.core.Core.setDisplayModeInternal (which DisplayMode, fullscreen
//! or windowed, the `borderless` option) over org.lwjglx.opengl.Display (read from its bytecode, `javap -c`):
//! - every mode and the desktop mode come from the primary monitor (`Display.init`: `monitor = glfwGetPrimaryMonitor()`,
//!   `desktopDisplayMode` = its glfwGetVideoMode; `getAvailableDisplayModes`: glfwGetVideoModes of that monitor);
//! - fullscreen: `glfwSetWindowMonitor(window, monitor, 0, 0, w, h, getTargetFrequency(mode))`, the refresh rate the
//!   desktop's when the mode has the desktop's size, else GLFW_DONT_CARE (GLFW then takes the highest rate of that
//!   size, `_glfwChooseVideoMode`), at the desktop's colour depth;
//! - borderless (not fullscreen): an undecorated window of the desktop mode's size at the monitor's origin
//!   (`calcWindowPos(true)`: 0, 0);
//! - windowed: the size asked, centred on the primary monitor (`calcWindowPos(false)`: `(desktop - mode) / 2`),
//!   resizable.
//!
//! `Core.width/height` then follow the window's framebuffer (Core.init: `Core.width = Display.getWidth()`), so the
//! menu renders at the mode's own pixels: a fullscreen below the monitor's size is a real video mode change, scaled
//! by the monitor, not a small image stretched over the desktop.

use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    monitor::{MonitorHandle, VideoModeHandle},
    window::{Fullscreen, Window, WindowAttributes},
};
use zomboid_engine::zombie::core::display_mode::{choose_fullscreen, DisplayMode as Mode};
use zomboid_engine::zombie::lua::client_boot::{DisplayModes, DisplayRequest};

fn mode_of(m: &VideoModeHandle) -> Mode {
    Mode {
        width: m.size().width as i32,
        height: m.size().height as i32,
        bpp: i32::from(m.bit_depth()),
        freq: (m.refresh_rate_millihertz() / 1000) as i32,
    }
}

/// The monitor's modes in glfwGetVideoModes' order (ascending colour depth, then area, then width, then refresh
/// rate; duplicates removed).
fn glfw_modes(monitor: &MonitorHandle) -> Vec<(Mode, VideoModeHandle)> {
    let mut modes: Vec<(Mode, VideoModeHandle)> =
        monitor.video_modes().map(|h| (mode_of(&h), h)).collect();
    modes.sort_by_key(|(m, _)| (m.bpp, m.width * m.height, m.width, m.freq));
    modes.dedup_by_key(|(m, _)| *m);
    modes
}

/// Display.getDesktopDisplayMode: the primary monitor's current mode (1280 x 720 with no monitor, the headless
/// size the oracles run at).
pub fn desktop_mode(monitor: Option<&MonitorHandle>) -> Mode {
    let Some(m) = monitor else {
        return Mode {
            width: 1280,
            height: 720,
            bpp: 32,
            freq: 60,
        };
    };
    let size = m.size();
    let freq = m
        .refresh_rate_millihertz()
        .map_or(60, |r| (r / 1000) as i32);
    let bpp = glfw_modes(m)
        .iter()
        .filter(|(x, _)| {
            x.width == size.width as i32 && x.height == size.height as i32 && x.freq == freq
        })
        .map(|(x, _)| x.bpp)
        .max()
        .unwrap_or(32);
    Mode {
        width: size.width as i32,
        height: size.height as i32,
        bpp,
        freq,
    }
}

/// Display.getDesktopDisplayMode and Display.getAvailableDisplayModes of the primary monitor, for the engine's Core
/// (setDisplayModeInternal's choice, getScreenModes' screenresolution.ini).
pub fn display_modes(monitor: Option<&MonitorHandle>) -> DisplayModes {
    DisplayModes {
        desktop: desktop_mode(monitor),
        modes: monitor.map_or_else(Vec::new, |m| {
            glfw_modes(m).into_iter().map(|(x, _)| x).collect()
        }),
    }
}

/// The exclusive fullscreen mode setDisplayModeInternal picks for `req` (None: "Failed to find value mode") and its
/// size: glfwSetWindowMonitor at the desktop's depth; the desktop's rate at the desktop's size, else
/// GLFW_DONT_CARE (the highest rate).
fn exclusive(
    req: DisplayRequest,
    monitor: &MonitorHandle,
    desktop: Mode,
) -> Option<(Fullscreen, PhysicalSize<u32>)> {
    // Windows exclusive mode can keep the game above the Alt+Tab target.
    // Keep the desktop video mode unless exclusive mode is explicitly requested.
    if cfg!(windows) && std::env::var_os("PZ_EXCLUSIVE_FULLSCREEN").is_none() {
        return Some((
            Fullscreen::Borderless(Some(monitor.clone())),
            monitor.size(),
        ));
    }
    let modes = glfw_modes(monitor);
    let list: Vec<Mode> = modes.iter().map(|(x, _)| *x).collect();
    let chosen = list[choose_fullscreen(&list, req.width, req.height, desktop)?];
    let want_freq =
        (chosen.width == desktop.width && chosen.height == desktop.height).then_some(desktop.freq);
    let handle = modes
        .iter()
        .filter(|(x, _)| x.width == chosen.width && x.height == chosen.height)
        .max_by_key(|(x, _)| {
            (
                x.bpp == desktop.bpp,
                want_freq.is_none_or(|f| x.freq == f),
                x.freq,
            )
        })
        .map(|(_, h)| h.clone())?;
    Some((
        Fullscreen::Exclusive(handle),
        PhysicalSize::new(chosen.width as u32, chosen.height as u32),
    ))
}

/// lwjglx Display.calcWindowPos(false): a window of `w` x `h` centred on the primary monitor.
fn centred(
    monitor: Option<&MonitorHandle>,
    desktop: Mode,
    w: i32,
    h: i32,
) -> PhysicalPosition<i32> {
    let origin = monitor.map_or(PhysicalPosition::new(0, 0), MonitorHandle::position);
    PhysicalPosition::new(
        origin.x + (desktop.width - w) / 2,
        origin.y + (desktop.height - h) / 2,
    )
}

/// The window Core.init / setDisplayModeInternal make for `req` on the primary monitor.
pub fn window_attributes(
    req: DisplayRequest,
    monitor: Option<&MonitorHandle>,
    desktop: Mode,
) -> WindowAttributes {
    // `--no-focus` (measuring runs) and ZOMBOID_BACKGROUND (diagnostic): the window opens without taking the keyboard
    // from what the user is doing
    let attrs = WindowAttributes::default().with_active(
        std::env::var_os("ZOMBOID_BACKGROUND").is_none()
            && !std::env::args().any(|a| a == "--no-focus"),
    );
    if req.fullscreen {
        if let Some((full, size)) = monitor.and_then(|m| exclusive(req, m, desktop)) {
            return attrs.with_inner_size(size).with_fullscreen(Some(full));
        }
        // "Failed to find value mode": the display stays as created (a window of the asked size)
    } else if req.borderless {
        let origin = monitor.map_or(PhysicalPosition::new(0, 0), MonitorHandle::position);
        return attrs
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(PhysicalSize::new(
                desktop.width as u32,
                desktop.height as u32,
            ))
            .with_position(origin);
    }
    attrs
        .with_inner_size(PhysicalSize::new(
            req.width.max(1) as u32,
            req.height.max(1) as u32,
        ))
        .with_position(centred(monitor, desktop, req.width, req.height))
        .with_resizable(true)
}

/// Core.setDisplayModeInternal's Display calls on the window made already (`Display.setBorderlessWindow`,
/// `setDisplayModeAndFullscreen` or `setDisplayMode` + `setFullscreen(false)`, `setResizable`), for a mode the
/// engine's Core chose (`DisplayHost.pending`). Returns the display's new size (RenderThread.displayWidth/Height)
/// when the window took it at once, else None (a Resized event brings it). A window leaving fullscreen or borderless
/// is centred again (lwjglx `calcWindowPos(false)`); a window that stays windowed keeps its place (UNKNOWN whether
/// lwjglx's setDisplayMode moves it).
pub fn apply(
    window: &Window,
    req: DisplayRequest,
    monitor: Option<&MonitorHandle>,
    desktop: Mode,
) -> Option<PhysicalSize<u32>> {
    let was_windowed = window.fullscreen().is_none() && window.is_decorated();
    if req.fullscreen {
        let (full, size) = monitor.and_then(|m| exclusive(req, m, desktop))?;
        window.set_fullscreen(Some(full));
        return Some(size);
    }
    window.set_fullscreen(None);
    if req.borderless {
        window.set_decorations(false);
        window.set_resizable(false);
        window.set_outer_position(
            monitor.map_or(PhysicalPosition::new(0, 0), MonitorHandle::position),
        );
        return window.request_inner_size(PhysicalSize::new(
            desktop.width as u32,
            desktop.height as u32,
        ));
    }
    window.set_decorations(true);
    window.set_resizable(true);
    let taken = window.request_inner_size(PhysicalSize::new(
        req.width.max(1) as u32,
        req.height.max(1) as u32,
    ));
    if !was_windowed {
        window.set_outer_position(centred(monitor, desktop, req.width, req.height));
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window for a windowed request is the size asked, centred on the desktop.
    #[test]
    fn windowed_request_is_centred_at_its_size() {
        let desktop = Mode {
            width: 2560,
            height: 1440,
            bpp: 32,
            freq: 165,
        };
        assert_eq!(
            centred(None, desktop, 1280, 720),
            PhysicalPosition::new(640, 360)
        );
    }
}
