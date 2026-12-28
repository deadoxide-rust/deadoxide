//! zombie.core.Core.initFBOs and supportsFBO: the safe mode and whether the camera may zoom.
use crate::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2;

/// Core's `supportsFbo` and the statics `safeMode`, `safeModeForced` (the `-safemode` argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBuffers {
    pub supports_fbo: bool,
    pub safe_mode: bool,
    pub safe_mode_forced: bool,
}

impl Default for FrameBuffers {
    /// The field initialisers.
    fn default() -> Self {
        FrameBuffers {
            supports_fbo: true,
            safe_mode: false,
            safe_mode_forced: false,
        }
    }
}

impl FrameBuffers {
    /// zombie.core.Core.initFBOs: `zoomEnabled` from the zoom option, then the safe mode. Returns the line it logs.
    /// `made`: see `supports_fbo`.
    pub fn init_fbos(
        &mut self,
        offscreen_buffer: &mut MultiTextureFbo2,
        option_zoom: bool,
        made: bool,
    ) -> String {
        offscreen_buffer.zoom_enabled = option_zoom;
        if self.safe_mode_forced {
            self.safe_mode = true;
        } else {
            self.supports_fbo(offscreen_buffer, made);
        }
        format!("SafeMode is {}", if self.safe_mode { "on" } else { "off" })
    }

    /// zombie.core.Core.supportsFBO: `made` is `offscreenBuffer.current != null`, or else
    /// `TextureFBO.checkFBOSupport() && setupMultiFBO()` (the renderer's textures, the host's own); without them the
    /// safe mode goes on and the zoom off.
    pub fn supports_fbo(&mut self, offscreen_buffer: &mut MultiTextureFbo2, made: bool) -> bool {
        if self.safe_mode {
            offscreen_buffer.zoom_enabled = false;
            false
        } else if !self.supports_fbo {
            false
        } else if made {
            true
        } else {
            self.supports_fbo = false;
            self.safe_mode = true;
            offscreen_buffer.zoom_enabled = false;
            false
        }
    }
}
