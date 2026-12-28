//! org.lwjglx.opengl.DisplayMode and the mode choice of zombie.core.Core.setDisplayModeInternal (fullscreen branch).
//! The modes themselves come from the window client (Display.getAvailableDisplayModes: glfwGetVideoModes of the
//! primary monitor; Display.getDesktopDisplayMode: its current mode).

/// org.lwjglx.opengl.DisplayMode: width, height, bits per pixel, frequency (Hz). Every GLFW mode is fullscreen
/// capable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMode {
    pub width: i32,
    pub height: i32,
    pub bpp: i32,
    pub freq: i32,
}

/// zombie.core.Core.setDisplayModeInternal, fullscreen branch: the DisplayMode of exactly `width` x `height` (the
/// highest frequency and depth, or the desktop's depth and frequency, which ends the search), else the mode
/// whose width is closest. The index into `modes`; None is "Failed to find value mode".
pub fn choose_fullscreen(
    modes: &[DisplayMode],
    width: i32,
    height: i32,
    desktop: DisplayMode,
) -> Option<usize> {
    let mut target: Option<usize> = None;
    let mut freq = 0;
    let mut closest: Option<usize> = None;
    for (i, current) in modes.iter().enumerate() {
        if current.width == width && current.height == height {
            if (target.is_none() || current.freq >= freq)
                && target.is_none_or(|t| current.bpp > modes[t].bpp)
            {
                target = Some(i);
                freq = current.freq;
            }
            if current.bpp == desktop.bpp && current.freq == desktop.freq {
                target = Some(i);
                break;
            }
        }
        if closest.is_none_or(|c| {
            (current.width - width).abs() < (modes[c].width - width).abs()
                || current.width == modes[c].width && current.freq > freq
        }) {
            closest = Some(i);
            freq = current.freq;
        }
    }
    target.or(closest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(width: i32, height: i32, bpp: i32, freq: i32) -> DisplayMode {
        DisplayMode {
            width,
            height,
            bpp,
            freq,
        }
    }

    /// A 2560 x 1440 desktop at 144 Hz: 1280 x 720 picks the mode of that size at the desktop's depth and rate
    /// (the break), a size the monitor lacks falls back to the mode of the closest width.
    #[test]
    fn fullscreen_takes_the_exact_size_else_the_closest_width() {
        let desktop = m(2560, 1440, 32, 144);
        let modes = [
            m(1280, 720, 32, 60),
            m(1280, 720, 32, 144),
            m(1280, 720, 32, 120),
            m(1920, 1080, 32, 144),
            m(2560, 1440, 32, 144),
        ];
        assert_eq!(choose_fullscreen(&modes, 1280, 720, desktop), Some(1));
        assert_eq!(choose_fullscreen(&modes, 2000, 1100, desktop), Some(3));
        assert_eq!(choose_fullscreen(&[], 1280, 720, desktop), None);
    }
}
