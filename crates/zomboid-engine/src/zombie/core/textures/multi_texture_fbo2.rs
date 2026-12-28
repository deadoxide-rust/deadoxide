//! zombie.core.textures.MultiTextureFBO2: the camera's zoom of player 0. Its textures are the renderer's own; split
//! screen is NOT PORTED (one player).

/// `zoomLevelsDefault`: world pixels per screen pixel, the farthest first.
const ZOOM_LEVELS_DEFAULT: [f32; 10] = [2.5, 2.25, 2.0, 1.75, 1.5, 1.25, 1.0, 0.75, 0.5, 0.25];

/// What `update` reads of the camera's character for the automatic zoom.
#[derive(Clone, Copy, Debug, Default)]
pub struct AutoZoomInput {
    /// `IsoCamera.getRightClickOffX/Y`
    pub right_click_off: (f32, f32),
    /// `shouldAutoZoomIn`
    pub zoom_in: bool,
    pub in_vehicle: bool,
}

#[derive(Clone, Debug)]
pub struct MultiTextureFbo2 {
    zoom_levels: Vec<f32>,
    zoom: f32,
    target_zoom: f32,
    zoomed_in_level: f32,
    zoomed_out_level: f32,
    pub auto_zoom: bool,
    pub zoom_enabled: bool,
}

impl Default for MultiTextureFbo2 {
    fn default() -> Self {
        let mut v = MultiTextureFbo2 {
            zoom_levels: Vec::new(),
            zoom: 1.0,
            target_zoom: 1.0,
            zoomed_in_level: 0.0,
            zoomed_out_level: 0.0,
            auto_zoom: false,
            zoom_enabled: true,
        };
        v.set_zoom_levels_from_option("");
        v.create();
        v
    }
}

impl MultiTextureFbo2 {
    /// zombie.core.textures.MultiTextureFBO2.getZoom
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// zombie.core.textures.MultiTextureFBO2.getTargetZoom
    pub fn target_zoom(&self) -> f32 {
        self.target_zoom
    }

    /// zombie.core.textures.MultiTextureFBO2.setZoomAndTargetZoom
    pub fn set_zoom_and_target_zoom(&mut self, value: f32) {
        self.zoom = value;
        self.target_zoom = value;
    }

    /// zombie.core.textures.MultiTextureFBO2.setZoomLevelsFromOption
    pub fn set_zoom_levels_from_option(&mut self, levels: &str) {
        self.zoom_levels = ZOOM_LEVELS_DEFAULT.to_vec();
        // String.split drops the empty strings at the end: a text of separators alone has no part
        if levels.split(';').all(str::is_empty) {
            return;
        }
        let mut percents: Vec<i32> = Vec::new();
        for s in levels.split(';').filter(|s| !s.is_empty()) {
            let Some(percent) = crate::java::parse_int(s) else {
                continue;
            };
            let known = |l: &f32| (l * 100.0 + 0.5).floor() as i32 == percent;
            if self.zoom_levels.iter().any(known) && !percents.contains(&percent) {
                percents.push(percent);
            }
        }
        if !percents.contains(&100) {
            percents.push(100);
        }
        percents.sort_by(|a, b| b.cmp(a));
        self.zoom_levels = percents.iter().map(|p| *p as f32 / 100.0).collect();
    }

    /// zombie.core.textures.MultiTextureFBO2.destroy, then create: the levels of the automatic zoom, and 1 again.
    pub fn recreate(&mut self) {
        self.set_zoom_and_target_zoom(1.0);
        self.create();
    }

    fn create(&mut self) {
        self.zoomed_in_level = self.zoom_levels[self.zoom_levels.len() - 1];
        self.zoomed_out_level = self.zoom_levels[0];
    }

    /// zombie.core.textures.MultiTextureFBO2.update. `character`: the camera's character;
    /// `multiplier_ratio`: `GameTime.getMultiplier() / GameTime.getTrueMultiplier()`.
    pub fn update(&mut self, character: Option<AutoZoomInput>, multiplier_ratio: f32) {
        if !self.zoom_enabled {
            self.set_zoom_and_target_zoom(1.0);
        }
        if let (true, Some(c), true) = (self.auto_zoom, character, self.zoom_enabled) {
            let (x, y) = c.right_click_off;
            let dist = ((x * x + y * y) as f64).sqrt() as f32;
            let mut delta = dist / 300.0;
            if delta > 1.0 {
                delta = 1.0;
            }
            let mut zoom = if c.zoom_in {
                self.zoomed_in_level
            } else {
                self.zoomed_out_level
            };
            zoom += delta;
            if zoom > self.zoom_levels[0] {
                zoom = self.zoom_levels[0];
            }
            if c.in_vehicle {
                zoom = self.max_zoom();
            }
            self.target_zoom = zoom;
        }
        let mut step = 0.004 * multiplier_ratio * 1.5;
        if !self.auto_zoom {
            step *= 5.0;
        }
        if self.target_zoom > self.zoom {
            self.zoom += step;
            if self.zoom > self.target_zoom || (self.zoom - self.target_zoom).abs() < 0.001 {
                self.zoom = self.target_zoom;
            }
        }
        if self.target_zoom < self.zoom {
            self.zoom -= step;
            if self.zoom < self.target_zoom || (self.zoom - self.target_zoom).abs() < 0.001 {
                self.zoom = self.target_zoom;
            }
        }
    }

    /// zombie.core.textures.MultiTextureFBO2.doZoomScroll
    pub fn do_zoom_scroll(&mut self, del: i32) {
        self.target_zoom = self.next_zoom(del);
    }

    /// zombie.core.textures.MultiTextureFBO2.getNextZoom
    pub fn next_zoom(&self, del: i32) -> f32 {
        if !self.zoom_enabled {
            return 1.0;
        }
        let levels = &self.zoom_levels;
        if del > 0 {
            for i in (1..levels.len()).rev() {
                if self.target_zoom == levels[i] {
                    return levels[i - 1];
                }
            }
        } else if del < 0 {
            for i in 0..levels.len() - 1 {
                if self.target_zoom == levels[i] {
                    return levels[i + 1];
                }
            }
        }
        self.target_zoom
    }

    /// zombie.core.textures.MultiTextureFBO2.getMinZoom
    pub fn min_zoom(&self) -> f32 {
        if self.zoom_enabled {
            self.zoom_levels[self.zoom_levels.len() - 1]
        } else {
            1.0
        }
    }

    /// zombie.core.textures.MultiTextureFBO2.getMaxZoom
    pub fn max_zoom(&self) -> f32 {
        if self.zoom_enabled {
            self.zoom_levels[0]
        } else {
            1.0
        }
    }
}
