//! zombie.worldMap.MapProjection: the web-mercator zoom <-> metres per pixel conversions the world map's view uses.
//! `Math.pow` / `Math.log` are fdlibm's (`java_fdlibm`); the game's JRE runs HotSpot's x86-64 intrinsics, which
//! differ from fdlibm in the last bit for some inputs (docs/COMPATIBILITY.md, `fdlibm`): the `worldmapview` case
//! measures the values the spawn map reaches.
use crate::java_fdlibm;

/// MapProjection.EARTH_CIRCUMFERENCE_METERS
const EARTH_CIRCUMFERENCE_METERS: f64 = 4.007501668557849E7;

/// zombie.worldMap.MapProjection.metersPerPixelAtZoom
pub fn meters_per_pixel_at_zoom(zoom: f64, tile_size: f64) -> f64 {
    EARTH_CIRCUMFERENCE_METERS / (exp2(zoom) * tile_size)
}

/// zombie.worldMap.MapProjection.zoomAtMetersPerPixel
pub fn zoom_at_meters_per_pixel(meters_per_pixel: f64, tile_size: f64) -> f64 {
    log2(EARTH_CIRCUMFERENCE_METERS / (meters_per_pixel * tile_size))
}

/// zombie.worldMap.MapProjection.exp2: `Math.pow(2.0, n)`
pub fn exp2(n: f64) -> f64 {
    java_fdlibm::pow(2.0, n)
}

/// zombie.worldMap.MapProjection.log2: `Math.log(n) / LOG_2`, `LOG_2 = Math.log(2.0)`
pub fn log2(n: f64) -> f64 {
    java_fdlibm::log(n) / java_fdlibm::log(2.0)
}
