//! zombie.worldMap.WorldMapImages: one image pyramid zip of a world map, and the static `s_filenameToImages` cache
//! (held by the Lua state as `State.world_map_images`, reset by GameLoadingState through the loading host).
use std::collections::BTreeMap;

use super::image_pyramid::ImagePyramid;
use crate::zombie::core::math::pz_math;

/// zombie.worldMap.WorldMapImages
#[derive(Debug)]
pub struct WorldMapImages {
    absolute_path: String,
    pyramid: ImagePyramid,
}

impl WorldMapImages {
    /// zombie.worldMap.WorldMapImages.getAbsolutePath
    pub fn get_absolute_path(&self) -> &str {
        &self.absolute_path
    }
    /// zombie.worldMap.WorldMapImages.getPyramid
    pub fn get_pyramid(&self) -> &ImagePyramid {
        &self.pyramid
    }
    pub fn get_pyramid_mut(&mut self) -> &mut ImagePyramid {
        &mut self.pyramid
    }
    /// zombie.worldMap.WorldMapImages.getMinX
    pub fn get_min_x(&self) -> i32 {
        self.pyramid.get_min_x()
    }
    /// zombie.worldMap.WorldMapImages.getMinY
    pub fn get_min_y(&self) -> i32 {
        self.pyramid.get_min_y()
    }
    /// zombie.worldMap.WorldMapImages.getMaxX
    pub fn get_max_x(&self) -> i32 {
        self.pyramid.get_max_x()
    }
    /// zombie.worldMap.WorldMapImages.getMaxY
    pub fn get_max_y(&self) -> i32 {
        self.pyramid.get_max_y()
    }
    /// zombie.worldMap.WorldMapImages.getWidthInSquares
    pub fn get_width_in_squares(&self) -> i32 {
        self.get_max_x() - self.get_min_x() + 1
    }
    /// zombie.worldMap.WorldMapImages.getHeightInSquares
    pub fn get_height_in_squares(&self) -> i32 {
        self.get_max_y() - self.get_min_y() + 1
    }
    /// zombie.worldMap.WorldMapImages.getZoom: the pyramid level for a zoom (16+: 0 .. below 13: 4), clamped to the
    /// levels the zip has.
    pub fn get_zoom(&self, zoom_f: f32) -> i32 {
        let ptz = if f64::from(zoom_f) >= 16.0 {
            0
        } else if zoom_f >= 15.0 {
            1
        } else if zoom_f >= 14.0 {
            2
        } else if zoom_f >= 13.0 {
            3
        } else {
            4
        };
        pz_math::clamp_i32(ptz, self.pyramid.get_min_z(), self.pyramid.get_max_z())
    }
    /// zombie.worldMap.WorldMapImages.getResolution
    pub fn get_resolution(&self) -> f32 {
        self.pyramid.get_resolution()
    }
}

/// zombie.worldMap.WorldMapImages.s_filenameToImages
#[derive(Debug, Default)]
pub struct WorldMapImagesCache {
    pub filename_to_images: BTreeMap<String, WorldMapImages>,
}

impl WorldMapImagesCache {
    /// zombie.worldMap.WorldMapImages.getOrCreateWithFileName: the cached images of an existing zip (made and its
    /// pyramid opened the first time), None when the file does not exist. `exists` is `Files.exists` of the path.
    pub fn get_or_create_with_file_name(
        &mut self,
        absolute_path: &str,
        exists: bool,
    ) -> Option<&mut WorldMapImages> {
        if !exists {
            return None;
        }
        Some(
            self.filename_to_images
                .entry(absolute_path.to_owned())
                .or_insert_with(|| {
                    let mut pyramid = ImagePyramid::default();
                    pyramid.set_zip_file(absolute_path);
                    WorldMapImages {
                        absolute_path: absolute_path.to_owned(),
                        pyramid,
                    }
                }),
        )
    }

    pub fn get(&self, absolute_path: &str) -> Option<&WorldMapImages> {
        self.filename_to_images.get(absolute_path)
    }

    pub fn get_mut(&mut self, absolute_path: &str) -> Option<&mut WorldMapImages> {
        self.filename_to_images.get_mut(absolute_path)
    }

    /// zombie.worldMap.WorldMapImages.checkLoadingQueue (checkCalledQueue has nothing to do: a cancelled task
    /// leaves `fileTasks` in checkCancelQueue), followed by the file system's async update of each pyramid's tasks.
    pub fn check_loading_queue(&mut self) {
        for images in self.filename_to_images.values_mut() {
            images.pyramid.check_cancel_queue();
            images.pyramid.check_loading_queue();
            images.pyramid.finish_file_tasks();
        }
    }

    /// zombie.worldMap.WorldMapImages.startFrame
    pub fn start_frame(&mut self) {
        for images in self.filename_to_images.values_mut() {
            images.pyramid.start_frame();
        }
    }

    /// zombie.worldMap.WorldMapImages.endFrame
    pub fn end_frame(&mut self) {
        for images in self.filename_to_images.values_mut() {
            images.pyramid.end_frame();
        }
    }

    /// zombie.worldMap.WorldMapImages.Reset: destroy every entry (the textures are the UI renderer's image cache
    /// entries, dropped with it), then clear the map
    pub fn reset(&mut self) {
        self.filename_to_images.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // WorldMapImages.getOrCreateWithFileName: a path that does not exist is null and is not cached
    #[test]
    fn missing_file_is_not_cached() {
        let mut c = WorldMapImagesCache::default();
        assert!(c.get_or_create_with_file_name("nope.zip", false).is_none());
        assert!(c.filename_to_images.is_empty());
    }
}
