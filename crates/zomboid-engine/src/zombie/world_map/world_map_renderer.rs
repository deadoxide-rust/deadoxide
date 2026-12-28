//! zombie.worldMap.WorldMapRenderer: the view of a world map (zoom, centre, transition, the projection and model-view
//! matrices, UI <-> world conversions) and the part of its Drawer the spawn selection map draws: the image pyramid's
//! tiles (renderImagePyramid with calcVisiblePyramidTiles), paintAreasOutsideBounds and renderWorldBounds with its
//! drop shadow.
//!
//! The Drawer's output is a list of `MapDraw` in the map's own UI pixels (sceneToUI of each vertex through the
//! Drawer's model-view-projection), which the UI renderer turns into SpriteRenderer quads inside the map's stencil.
//! The map data's features, the style's layers, the visited cells and the cell grids are in map_features.rs.
//! Not ported: the zones and the other debug overlays, the players' 3D models.
use std::collections::HashSet;
use std::rc::Rc;

use super::image_pyramid::ImagePyramid;
use super::map_projection;
use super::rasterize;
use super::ui_world_map::WorldMapRenderer;
use super::world_map_images::WorldMapImages;
use crate::org::joml::matrix4f::Matrix4f;
use crate::org::joml::quaternionf::Quaternionf;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::opengl::vbo_renderer::{Run, VBORenderer};

/// zombie.worldMap.WorldMap's bounds in squares (`minX..maxX`, `minY..maxY`, inclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldMapBounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

impl WorldMapBounds {
    pub fn get_min_x_in_squares(&self) -> i32 {
        self.min_x
    }
    pub fn get_min_y_in_squares(&self) -> i32 {
        self.min_y
    }
    pub fn get_max_x_in_squares(&self) -> i32 {
        self.max_x
    }
    pub fn get_max_y_in_squares(&self) -> i32 {
        self.max_y
    }
    /// zombie.worldMap.WorldMap.getWidthInSquares
    pub fn get_width_in_squares(&self) -> i32 {
        self.max_x - self.min_x + 1
    }
    /// zombie.worldMap.WorldMap.getHeightInSquares
    pub fn get_height_in_squares(&self) -> i32 {
        self.max_y - self.min_y + 1
    }
    /// zombie.worldMap.WorldMap.getMaxXInCells
    pub fn get_max_x_in_cells(&self) -> i32 {
        self.max_x / 256
    }
    /// zombie.worldMap.WorldMap.getMaxYInCells
    pub fn get_max_y_in_cells(&self) -> i32 {
        self.max_y / 256
    }
}

/// WorldMapRenderer's view fields.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapView {
    /// `worldMap != null` (setMap was called)
    pub has_map: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub zoom: i32,
    pub zoom_f: f32,
    pub display_zoom_f: f32,
    pub center_world_x: f32,
    pub center_world_y: f32,
    zoom_ui_x: f32,
    zoom_ui_y: f32,
    zoom_world_x: f32,
    zoom_world_y: f32,
    transition_to: bool,
    transition_from_world_x: f32,
    transition_from_world_y: f32,
    transition_from_zoom_f: f32,
    transition_to_world_x: f32,
    transition_to_world_y: f32,
    transition_to_zoom_f: f32,
    pub transition_to_start_ms: i64,
    pub projection: Matrix4f,
    pub model_view: Matrix4f,
    pub model_view_projection: Matrix4f,
    model_view_change: Quaternionf,
    pub view_change_time: i64,
    pub is_isometric: bool,
    first_update: bool,
    pub drop_shadow_width: i32,
    max_zoom: f32,
}

impl Default for WorldMapView {
    /// The field initialisers of WorldMapRenderer.
    fn default() -> Self {
        WorldMapView {
            has_map: false,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            zoom: 0,
            zoom_f: 0.0,
            display_zoom_f: 0.0,
            center_world_x: 0.0,
            center_world_y: 0.0,
            zoom_ui_x: 0.0,
            zoom_ui_y: 0.0,
            zoom_world_x: 0.0,
            zoom_world_y: 0.0,
            transition_to: false,
            transition_from_world_x: 0.0,
            transition_from_world_y: 0.0,
            transition_from_zoom_f: 0.0,
            transition_to_world_x: 0.0,
            transition_to_world_y: 0.0,
            transition_to_zoom_f: 0.0,
            transition_to_start_ms: 0,
            projection: Matrix4f::default(),
            model_view: Matrix4f::default(),
            model_view_projection: Matrix4f::default(),
            model_view_change: Quaternionf::default(),
            view_change_time: 0,
            is_isometric: false,
            first_update: false,
            drop_shadow_width: 12,
            max_zoom: 18.0,
        }
    }
}

/// org.joml.Vector3f.normalize: `Math.invsqrt(x*x + (y*y + z*z))`, `1.0F / (float) Math.sqrt(r)`.
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let scalar = 1.0 / (v[0] * v[0] + (v[1] * v[1] + v[2] * v[2])).sqrt();
    [v[0] * scalar, v[1] * scalar, v[2] * scalar]
}

/// org.joml.Vector3f.dot: `fma(x, v.x, fma(y, v.y, z * v.z))` unfused.
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + (a[1] * b[1] + a[2] * b[2])
}

impl WorldMapRenderer {
    fn option(&self, name: &str) -> bool {
        self.options.iter().any(|o| o.name == name && o.value)
    }

    /// zombie.worldMap.WorldMapRenderer.calcMatrices
    fn calc_matrices(&self, projection: &mut Matrix4f, model_view: &mut Matrix4f) {
        let w = self.view.width;
        let h = self.view.height;
        projection.set_ortho(
            -w as f32 / 2.0,
            w as f32 / 2.0,
            h as f32 / 2.0,
            -h as f32 / 2.0,
            -2000.0,
            2000.0,
        );
        model_view.identity();
        if self.option("Isometric") {
            model_view.rotate_xyz(
                std::f64::consts::FRAC_PI_3 as f32,
                0.0,
                std::f64::consts::FRAC_PI_4 as f32,
            );
        }
    }

    fn viewport(&self) -> [i32; 4] {
        [0, 0, self.view.width, self.view.height]
    }

    /// zombie.worldMap.WorldMapRenderer.getCameraRay(uiX, uiY, modelViewProjection, ray): origin and direction.
    fn get_camera_ray(&self, ui_x: f32, ui_y: f32, mvp: &Matrix4f) -> ([f32; 3], [f32; 3]) {
        let mut m = *mvp;
        m.invert();
        let vp = self.viewport();
        let start = m.unproject_inv(ui_x, ui_y, 0.0, vp);
        let end = m.unproject_inv(ui_x, ui_y, 1.0, vp);
        let dir = normalize([end[0] - start[0], end[1] - start[1], end[2] - start[2]]);
        (start, dir)
    }

    /// zombie.worldMap.WorldMapRenderer.intersect_ray_plane with the plane z = 0 (point 0, normal (0, 0, 1)).
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn intersect_ray_plane(origin: [f32; 3], dir: [f32; 3]) -> Option<[f32; 3]> {
        let normal = [0.0f32, 0.0, 1.0];
        let u = [dir[0] * 10000.0, dir[1] * 10000.0, dir[2] * 10000.0];
        let w = [origin[0] - 0.0, origin[1] - 0.0, origin[2] - 0.0];
        let d = dot(normal, u);
        let n = -dot(normal, w);
        if d.abs() >= 1.0E-8 || d.is_nan() {
            let s = n / d;
            if !(s < 0.0) && !(s > 1.0) {
                return Some([
                    origin[0] + u[0] * s,
                    origin[1] + u[1] * s,
                    origin[2] + u[2] * s,
                ]);
            }
        }
        None
    }

    /// zombie.worldMap.WorldMapRenderer.uiToScene(uiX, uiY, modelViewProjection, out)
    fn ui_to_scene(&self, ui_x: f32, ui_y: f32, mvp: &Matrix4f) -> [f32; 3] {
        let (origin, dir) = self.get_camera_ray(ui_x, self.view.height as f32 - ui_y, mvp);
        Self::intersect_ray_plane(origin, dir).unwrap_or([0.0; 3])
    }

    /// zombie.worldMap.WorldMapRenderer.sceneToUI(x, y, z, modelViewProjection, out): window coordinates (y up).
    pub fn scene_to_ui(&self, x: f32, y: f32, z: f32, mvp: &Matrix4f) -> [f32; 3] {
        mvp.project(x, y, z, self.viewport())
    }

    /// The fresh projection * modelView of calcMatrices (the 5-argument uiToWorldX/Y).
    fn fresh_mvp(&self) -> Matrix4f {
        let mut projection = Matrix4f::default();
        let mut model_view = Matrix4f::default();
        self.calc_matrices(&mut projection, &mut model_view);
        let mut m = projection;
        m.mul(&model_view);
        m
    }

    fn ui_to_world(&self, ui_x: f32, ui_y: f32, zoom_f: f32, mvp: &Matrix4f) -> [f32; 3] {
        let p = self.ui_to_scene(ui_x, ui_y, mvp);
        let inv = 1.0 / self.get_world_scale(zoom_f);
        [p[0] * inv, p[1] * inv, p[2] * inv]
    }

    /// zombie.worldMap.WorldMapRenderer.uiToWorldX(uiX, uiY, zoomF, centerWorldX, centerWorldY): calcMatrices'
    /// matrices of the current size.
    pub fn ui_to_world_x_fresh(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cx: f32) -> f32 {
        self.ui_to_world(ui_x, ui_y, zoom_f, &self.fresh_mvp())[0] + cx
    }

    /// zombie.worldMap.WorldMapRenderer.uiToWorldY(uiX, uiY, zoomF, centerWorldX, centerWorldY)
    pub fn ui_to_world_y_fresh(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cy: f32) -> f32 {
        self.ui_to_world(ui_x, ui_y, zoom_f, &self.fresh_mvp())[1] + cy
    }

    /// zombie.worldMap.WorldMapRenderer.uiToWorldX(uiX, uiY, zoomF, centerWorldX, centerWorldY, modelViewProjection)
    pub fn ui_to_world_x(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cx: f32, mvp: &Matrix4f) -> f32 {
        self.ui_to_world(ui_x, ui_y, zoom_f, mvp)[0] + cx
    }

    /// zombie.worldMap.WorldMapRenderer.uiToWorldY(uiX, uiY, zoomF, centerWorldX, centerWorldY, modelViewProjection)
    pub fn ui_to_world_y(&self, ui_x: f32, ui_y: f32, zoom_f: f32, cy: f32, mvp: &Matrix4f) -> f32 {
        self.ui_to_world(ui_x, ui_y, zoom_f, mvp)[1] + cy
    }

    fn world_to_scene_ui(
        &self,
        wx: f32,
        wy: f32,
        zoom_f: f32,
        cx: f32,
        cy: f32,
        mvp: &Matrix4f,
    ) -> [f32; 3] {
        let ws = self.get_world_scale(zoom_f);
        self.scene_to_ui((wx - cx) * ws, (wy - cy) * ws, 0.0, mvp)
    }

    /// zombie.worldMap.WorldMapRenderer.worldToUIX(..., modelViewProjection)
    pub fn world_to_ui_x(
        &self,
        wx: f32,
        wy: f32,
        zoom_f: f32,
        cx: f32,
        cy: f32,
        mvp: &Matrix4f,
    ) -> f32 {
        self.world_to_scene_ui(wx, wy, zoom_f, cx, cy, mvp)[0]
    }

    /// zombie.worldMap.WorldMapRenderer.worldToUIY(..., modelViewProjection)
    pub fn world_to_ui_y(
        &self,
        wx: f32,
        wy: f32,
        zoom_f: f32,
        cx: f32,
        cy: f32,
        mvp: &Matrix4f,
    ) -> f32 {
        self.view.height as f32 - self.world_to_scene_ui(wx, wy, zoom_f, cx, cy, mvp)[1]
    }

    /// zombie.worldMap.WorldMapRenderer.getWorldScale
    pub fn get_world_scale(&self, zoom_f: f32) -> f32 {
        let tile_size = self.view.height;
        let mpp = map_projection::meters_per_pixel_at_zoom(f64::from(zoom_f), f64::from(tile_size));
        (1.0 / mpp) as f32
    }

    /// zombie.worldMap.WorldMapRenderer.zoomAt
    pub fn zoom_at(&mut self, map: &WorldMapBounds, mouse_x: i32, mouse_y: i32, delta: i32) {
        let v = &self.view;
        let world_x = self.ui_to_world_x_fresh(
            mouse_x as f32,
            mouse_y as f32,
            v.display_zoom_f,
            v.center_world_x,
        );
        let world_y = self.ui_to_world_y_fresh(
            mouse_x as f32,
            mouse_y as f32,
            v.display_zoom_f,
            v.center_world_y,
        );
        let base = self.get_base_zoom(map);
        let max = self.get_max_zoom();
        let v = &mut self.view;
        v.zoom_f = pz_math::clamp(v.zoom_f + delta as f32 / 2.0, base, max);
        v.zoom = v.zoom_f as i32;
        v.zoom_world_x = world_x;
        v.zoom_world_y = world_y;
        v.zoom_ui_x = mouse_x as f32;
        v.zoom_ui_y = mouse_y as f32;
    }

    /// zombie.worldMap.WorldMapRenderer.transitionTo: `now_ms` is System.currentTimeMillis().
    pub fn transition_to(
        &mut self,
        map: &WorldMapBounds,
        world_x: f32,
        world_y: f32,
        zoom_f: f32,
        now_ms: i64,
    ) {
        let base = self.get_base_zoom(map);
        let max = self.get_max_zoom();
        let v = &mut self.view;
        v.transition_from_world_x = v.center_world_x;
        v.transition_from_world_y = v.center_world_y;
        v.transition_from_zoom_f = v.display_zoom_f;
        v.transition_to_world_x = world_x;
        v.transition_to_world_y = world_y;
        v.transition_to_zoom_f = pz_math::clamp(zoom_f, base, max);
        v.transition_to = true;
        v.transition_to_start_ms = now_ms;
    }

    /// zombie.worldMap.WorldMapRenderer.centerOn
    pub fn center_on(&mut self, world_x: f32, world_y: f32) {
        let v = &mut self.view;
        v.center_world_x = world_x;
        v.center_world_y = world_y;
        if v.display_zoom_f != v.zoom_f {
            v.zoom_world_x = world_x;
            v.zoom_world_y = world_y;
            v.zoom_ui_x = v.width as f32 / 2.0;
            v.zoom_ui_y = v.height as f32 / 2.0;
        }
    }

    /// zombie.worldMap.WorldMapRenderer.moveView
    pub fn move_view(&mut self, dx: i32, dy: i32) {
        self.center_on(
            self.view.center_world_x + dx as f32,
            self.view.center_world_y + dy as f32,
        );
    }

    /// zombie.worldMap.WorldMapRenderer.getBaseZoom: the zoom that fits the whole map in the view.
    pub fn get_base_zoom(&self, map: &WorldMapBounds) -> f32 {
        let h = self.view.height;
        let w = self.view.width;
        let mut zoom = map_projection::zoom_at_meters_per_pixel(
            f64::from(map.get_height_in_squares()) / f64::from(h),
            f64::from(h),
        );
        if map.get_width_in_squares() as f32 * self.get_world_scale(zoom as f32) > w as f32 {
            zoom = map_projection::zoom_at_meters_per_pixel(
                f64::from(map.get_width_in_squares()) / f64::from(w),
                f64::from(h),
            );
        }
        if self.option("ClampBaseZoomToPoint5") {
            zoom = f64::from((zoom * 2.0) as i32) / 2.0;
        }
        pz_math::max(
            zoom as f32,
            if self.option("InfiniteZoom") {
                zoom as f32
            } else {
                12.0
            },
        )
    }

    /// zombie.worldMap.WorldMapRenderer.setZoom
    pub fn set_zoom(&mut self, map: &WorldMapBounds, zoom: f32) {
        let base = self.get_base_zoom(map);
        let max = self.get_max_zoom();
        let v = &mut self.view;
        v.zoom_f = pz_math::clamp(zoom, base, max);
        v.zoom = v.zoom_f as i32;
        v.display_zoom_f = v.zoom_f;
    }

    /// zombie.worldMap.WorldMapRenderer.setMaxZoom
    pub fn set_max_zoom(&mut self, max_zoom: f32) {
        self.view.max_zoom = pz_math::clamp(max_zoom, 0.0, 24.0);
    }

    /// zombie.worldMap.WorldMapRenderer.getMaxZoom
    pub fn get_max_zoom(&self) -> f32 {
        if self.option("InfiniteZoom") {
            24.0
        } else {
            self.view.max_zoom
        }
    }

    /// zombie.worldMap.WorldMapRenderer.resetView
    pub fn reset_view(&mut self, map: &WorldMapBounds) {
        let zoom_f = if self.view.width * self.view.height < 1 {
            12.0
        } else {
            self.get_base_zoom(map)
        };
        let v = &mut self.view;
        v.zoom_f = zoom_f;
        v.zoom = v.zoom_f as i32;
        v.center_world_x =
            map.get_min_x_in_squares() as f32 + map.get_width_in_squares() as f32 / 2.0;
        v.center_world_y =
            map.get_min_y_in_squares() as f32 + map.get_height_in_squares() as f32 / 2.0;
        v.zoom_world_x = v.center_world_x;
        v.zoom_world_y = v.center_world_y;
        v.zoom_ui_x = v.width as f32 / 2.0;
        v.zoom_ui_y = v.height as f32 / 2.0;
    }

    /// zombie.worldMap.WorldMapRenderer.setMap
    pub fn set_map(&mut self, x: i32, y: i32, width: i32, height: i32) {
        let v = &mut self.view;
        v.has_map = true;
        v.x = x;
        v.y = y;
        v.width = width;
        v.height = height;
    }

    /// zombie.worldMap.WorldMapRenderer.updateView: the zoom animation (`millis_since_last_render` is
    /// UIManager.getMillisSinceLastRender), the transition (`now_ms` is System.currentTimeMillis) and the matrices.
    pub fn update_view(
        &mut self,
        map: &WorldMapBounds,
        millis_since_last_render: f64,
        now_ms: i64,
    ) {
        if !(self.view.has_map
            && map.get_width_in_squares() > 1
            && map.get_height_in_squares() > 1
            && self.view.width >= 1
            && self.view.height >= 1)
        {
            return;
        }
        if self.view.display_zoom_f == 0.0 {
            self.view.display_zoom_f = self.view.zoom_f;
        }
        if self.view.display_zoom_f != self.view.zoom_f {
            let v = &mut self.view;
            let dt = (millis_since_last_render / 750.0) as f32;
            let diff = (v.zoom_f - v.display_zoom_f).abs();
            let mult = if diff > 0.25 { diff / 0.25 } else { 1.0 };
            if v.display_zoom_f < v.zoom_f {
                v.display_zoom_f = pz_math::min(v.display_zoom_f + dt * mult, v.zoom_f);
            } else if v.display_zoom_f > v.zoom_f {
                v.display_zoom_f = pz_math::max(v.display_zoom_f - dt * mult, v.zoom_f);
            }
            let (ux, uy, dz) = (v.zoom_ui_x, v.zoom_ui_y, v.display_zoom_f);
            let world_x2 = self.ui_to_world_x_fresh(ux, uy, dz, 0.0);
            let world_y2 = self.ui_to_world_y_fresh(ux, uy, dz, 0.0);
            let v = &mut self.view;
            v.center_world_x = v.zoom_world_x - world_x2;
            v.center_world_y = v.zoom_world_y - world_y2;
        }
        let isometric = self.option("Isometric");
        if !self.view.first_update {
            self.view.first_update = true;
            self.view.is_isometric = isometric;
        }
        if self.view.is_isometric != isometric {
            self.view.is_isometric = isometric;
            if self.view.view_change_time + 175 < now_ms {
                self.view.model_view_change =
                    Quaternionf::from_unnormalized_4(&self.view.model_view);
            }
            self.view.view_change_time = now_ms;
        }
        if self.view.transition_to {
            let v = &mut self.view;
            let elapsed = now_ms - v.transition_to_start_ms;
            if elapsed >= 600 {
                v.transition_to = false;
                v.center_world_x = v.transition_to_world_x;
                v.center_world_y = v.transition_to_world_y;
                v.zoom_f = v.transition_to_zoom_f;
                v.zoom = pz_math::floor(v.zoom_f) as i32;
                v.display_zoom_f = v.zoom_f;
            } else {
                let mut f = elapsed as f32 / 600.0;
                f = pz_math::lerp_func_ease_out_in_quad(f);
                v.center_world_x =
                    pz_math::lerp(v.transition_from_world_x, v.transition_to_world_x, f);
                v.center_world_y =
                    pz_math::lerp(v.transition_from_world_y, v.transition_to_world_y, f);
                v.zoom_f = pz_math::lerp(v.transition_from_zoom_f, v.transition_to_zoom_f, f);
                v.zoom = pz_math::floor(v.zoom_f) as i32;
                v.display_zoom_f = v.zoom_f;
            }
        }
        let mut projection = Matrix4f::default();
        let mut model_view = Matrix4f::default();
        self.calc_matrices(&mut projection, &mut model_view);
        let v = &mut self.view;
        if v.view_change_time + 175 > now_ms {
            let f = (v.view_change_time + 175 - now_ms) as f32 / 175.0;
            let to = Quaternionf::from_unnormalized_4(&model_view);
            model_view = Matrix4f::rotation(&v.model_view_change.slerp(&to, 1.0 - f));
        }
        v.projection = projection;
        v.model_view = model_view;
        let mut mvp = projection;
        mvp.mul(&model_view);
        v.model_view_projection = mvp;
    }
}

/// What the Drawer draws, in the map's UI pixels (y down, origin at the map's top-left).
#[derive(Clone, Debug, PartialEq)]
pub enum MapDraw {
    /// A pyramid tile: the texture (`@zip@/<zip>!/<entry>`), four corners (top-left, top-right, bottom-right,
    /// bottom-left) with their UVs, the colour, and the pyramid's GL clamp and filters.
    Tile {
        texture: String,
        xy: [[f32; 2]; 4],
        uv: [[f32; 2]; 4],
        rgba: [f32; 4],
        min_filter: i32,
        mag_filter: i32,
    },
    /// An untextured quad (four corners as above), one colour per corner.
    Quad {
        xy: [[f32; 2]; 4],
        rgba: [[f32; 4]; 4],
    },
    /// An untextured triangle, one colour per corner.
    Triangle {
        xy: [[f32; 2]; 3],
        rgba: [[f32; 4]; 3],
    },
    /// A GL line of that width.
    Line {
        xy: [[f32; 2]; 2],
        width: f32,
        rgba: [f32; 4],
    },
    /// The VBORenderer's runs, in the WINDOW's pixels
    Runs(Rc<Vec<Run>>),
}

/// zombie.worldMap.WorldMapRenderer.Drawer, the fields its pyramid and bounds drawing reads (as Drawer.init sets
/// them) and the tile rasterisation state.
#[derive(Clone, Debug, Default)]
pub struct Drawer {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub center_world_x: f32,
    pub center_world_y: f32,
    pub zoom: i32,
    pub zoom_f: f32,
    pub world_scale: f32,
    pub render_origin_x: f32,
    pub render_origin_y: f32,
    pub model_view_projection: Matrix4f,
    /// UIWorldMap.color (paintAreasOutsideBounds' fill)
    pub fill: [f32; 4],
    pub rasterize_pyramid_xy: Vec<i32>,
    /// The cells in view: x, y of each
    pub rasterize_xy: Vec<i32>,
    pub(super) rasterize_set: HashSet<i32>,
    pub rasterize_min_tile_x: f32,
    pub rasterize_min_tile_y: f32,
    pub rasterize_max_tile_x: f32,
    pub rasterize_max_tile_y: f32,
    pub rasterize_tile_bounds: [i32; 4],
    pub(super) rendered_tiles: Vec<u8>,
    pub draws: Vec<MapDraw>,
    /// WorldMapRenderer.vboLines
    pub vbo: VBORenderer,
    pub render_cell_x: f32,
    pub render_cell_y: f32,
    pub triangulations_this_frame: i32,
}

impl Drawer {
    /// zombie.worldMap.WorldMapRenderer.Drawer.init: the view's state for this frame.
    pub fn init(&mut self, renderer: &WorldMapRenderer, map: &WorldMapBounds, fill: [f32; 4]) {
        let v = &renderer.view;
        self.x = v.x;
        self.y = v.y;
        self.width = v.width;
        self.height = v.height;
        self.center_world_x = v.center_world_x;
        self.center_world_y = v.center_world_y;
        self.zoom_f = v.display_zoom_f;
        self.zoom = self.zoom_f as i32;
        self.world_scale = renderer.get_world_scale(self.zoom_f);
        self.render_origin_x =
            (map.get_min_x_in_squares() as f32 - self.center_world_x) * self.world_scale;
        self.render_origin_y =
            (map.get_min_y_in_squares() as f32 - self.center_world_y) * self.world_scale;
        self.model_view_projection = v.model_view_projection;
        self.fill = fill;
        self.triangulations_this_frame = 0;
        self.draws.clear();
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.uiToWorldX
    pub fn ui_to_world_x(&self, r: &WorldMapRenderer, ui_x: f32, ui_y: f32) -> f32 {
        r.ui_to_world_x(
            ui_x,
            ui_y,
            self.zoom_f,
            self.center_world_x,
            &self.model_view_projection,
        )
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.uiToWorldY
    pub fn ui_to_world_y(&self, r: &WorldMapRenderer, ui_x: f32, ui_y: f32) -> f32 {
        r.ui_to_world_y(
            ui_x,
            ui_y,
            self.zoom_f,
            self.center_world_y,
            &self.model_view_projection,
        )
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.getZoomAdjustedForPyramidScale
    pub fn get_zoom_adjusted_for_pyramid_scale(&self, zoom_f: f32, images: &WorldMapImages) -> f64 {
        let mppaz = map_projection::meters_per_pixel_at_zoom(
            f64::from(zoom_f),
            f64::from(self.height as f32 * images.get_resolution() * 2.0),
        );
        map_projection::zoom_at_meters_per_pixel(mppaz, f64::from(self.height))
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.calcVisiblePyramidTiles: the tiles of level `ptz` the view's two
    /// triangles cover, inside the map's bounds (`Core.debug` is off: no padding).
    pub fn calc_visible_pyramid_tiles(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        images: &WorldMapImages,
        ptz: i32,
    ) {
        let pad = 0i32;
        let meters_per_tile = images.get_pyramid().calculate_meters_per_tile(ptz) as f32;
        let ox = images.get_min_x() as f32;
        let oy = images.get_min_y() as f32;
        let (w, h) = (self.width, self.height);
        let pf = pad as f32;
        let x_tl = (self.ui_to_world_x(r, pf + 0.0, pf + 0.0) - ox) / meters_per_tile;
        let y_tl = (self.ui_to_world_y(r, pf + 0.0, pf + 0.0) - oy) / meters_per_tile;
        let x_tr = (self.ui_to_world_x(r, (w - pad) as f32, 0.0 + pf) - ox) / meters_per_tile;
        let y_tr = (self.ui_to_world_y(r, (w - pad) as f32, 0.0 + pf) - oy) / meters_per_tile;
        let x_br =
            (self.ui_to_world_x(r, (w - pad) as f32, (h - pad) as f32) - ox) / meters_per_tile;
        let y_br =
            (self.ui_to_world_y(r, (w - pad) as f32, (h - pad) as f32) - oy) / meters_per_tile;
        let x_bl = (self.ui_to_world_x(r, 0.0 + pf, (h - pad) as f32) - ox) / meters_per_tile;
        let y_bl = (self.ui_to_world_y(r, 0.0 + pf, (h - pad) as f32) - oy) / meters_per_tile;
        self.rasterize_pyramid_xy.clear();
        self.rasterize_set.clear();
        self.rasterize_min_tile_x = ((map.get_min_x_in_squares() - images.get_min_x()) as f32
            / meters_per_tile) as i32 as f32;
        self.rasterize_min_tile_y = ((map.get_min_y_in_squares() - images.get_min_y()) as f32
            / meters_per_tile) as i32 as f32;
        self.rasterize_max_tile_x =
            (map.get_max_x_in_squares() - images.get_min_x()) as f32 / meters_per_tile;
        self.rasterize_max_tile_y =
            (map.get_max_y_in_squares() - images.get_min_y()) as f32 / meters_per_tile;
        let (min_x, min_y, max_x, max_y) = (
            self.rasterize_min_tile_x,
            self.rasterize_min_tile_y,
            self.rasterize_max_tile_x,
            self.rasterize_max_tile_y,
        );
        let xy = &mut self.rasterize_pyramid_xy;
        let set = &mut self.rasterize_set;
        // Drawer.rasterizeTilesCallback
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let mut cb = |x: i32, y: i32| {
            let set_id = x.wrapping_add(y.wrapping_mul(1000));
            if !set.contains(&set_id) {
                let (xf, yf) = (x as f32, y as f32);
                if !(xf < min_x) && !(xf > max_x) && !(yf < min_y) && !(yf > max_y) {
                    set.insert(set_id);
                    xy.push(x);
                    xy.push(y);
                }
            }
        };
        rasterize::scan_triangle(x_bl, y_bl, x_br, y_br, x_tr, y_tr, -1000, 1000, &mut cb);
        rasterize::scan_triangle(x_tr, y_tr, x_tl, y_tl, x_bl, y_bl, -1000, 1000, &mut cb);
        self.rasterize_tile_bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        let mut i = 0;
        while i + 1 < self.rasterize_pyramid_xy.len() {
            let ptx = self.rasterize_pyramid_xy[i];
            let pty = self.rasterize_pyramid_xy[i + 1];
            let b = &mut self.rasterize_tile_bounds;
            b[0] = b[0].min(ptx);
            b[1] = b[1].min(pty);
            b[2] = b[2].max(ptx);
            b[3] = b[3].max(pty);
            i += 2;
        }
    }

    /// A scene point (the model-view's plane) in the map's UI pixels: sceneToUI, then y down.
    pub fn to_ui(&self, r: &WorldMapRenderer, x: f32, y: f32) -> [f32; 2] {
        let p = r.scene_to_ui(x, y, 0.0, &self.model_view_projection);
        [p[0], self.height as f32 - p[1]]
    }

    #[allow(clippy::too_many_arguments)]
    fn add_tile(
        &mut self,
        r: &WorldMapRenderer,
        pyramid: &ImagePyramid,
        texture: String,
        xy: [[f64; 2]; 4],
        uv: [[f64; 2]; 4],
        rgba: [f32; 4],
    ) {
        let xy = xy.map(|p| self.to_ui(r, p[0] as f32, p[1] as f32));
        self.draws.push(MapDraw::Tile {
            texture,
            xy,
            uv: uv.map(|p| [p[0] as f32, p[1] as f32]),
            rgba,
            min_filter: pyramid.get_min_filter(),
            mag_filter: pyramid.get_mag_filter(),
        });
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderImagePyramid: the tiles of the view's level. `fill` is its style
    /// layer's colour (findPyramidStyleLayer); without a layer it is white, and an invisible one draws nothing.
    pub fn render_image_pyramid(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        images: &mut WorldMapImages,
        fill: Option<[f32; 4]>,
    ) {
        if !r.option("ImagePyramid") {
            return;
        }
        let ptz1 =
            images.get_zoom(self.get_zoom_adjusted_for_pyramid_scale(self.zoom_f, images) as f32);
        self.calc_visible_pyramid_tiles(r, map, images, ptz1);
        images
            .get_pyramid_mut()
            .calculate_required_tiles(&self.rasterize_pyramid_xy, ptz1);
        // WorldMapPyramidStyleLayer.isVisible
        if fill.is_some_and(|f| f[3] <= 0.0) {
            return;
        }
        let (min_x, max_x) = (map.get_min_x_in_squares(), map.get_max_x_in_squares());
        let (min_y, max_y) = (map.get_min_y_in_squares(), map.get_max_y_in_squares());
        let clip = [
            pz_math::clamp_i32(images.get_min_x(), min_x, max_x),
            pz_math::clamp_i32(images.get_min_y(), min_y, max_y),
            pz_math::clamp_i32(images.get_max_x(), min_x, max_x + 1),
            pz_math::clamp_i32(images.get_max_y(), min_y, max_y + 1),
        ];
        let xy = self.rasterize_pyramid_xy.clone();
        let rgba = fill.unwrap_or([1.0; 4]);
        self.draw_tiles(r, images, ptz1, clip, self.rasterize_tile_bounds, &xy, rgba);
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.drawImagePyramid(cellX, cellY, images, fill): the tiles over one cell
    pub fn draw_image_pyramid(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        images: &mut WorldMapImages,
        (cell_x, cell_y): (i32, i32),
        fill: [f32; 4],
    ) {
        if !r.option("ImagePyramid") {
            return;
        }
        let ptz1 =
            images.get_zoom(self.get_zoom_adjusted_for_pyramid_scale(self.zoom_f, images) as f32);
        let pyramid = images.get_pyramid();
        let Some(b) = pyramid.calculate_tiles_covering_cell(cell_x, cell_y, ptz1) else {
            return;
        };
        let in_cell = |v, cell: i32| pz_math::clamp_i32(v, cell * 256, (cell + 1) * 256);
        let (min_x, max_x) = (map.get_min_x_in_squares(), map.get_max_x_in_squares());
        let (min_y, max_y) = (map.get_min_y_in_squares(), map.get_max_y_in_squares());
        let clip = [
            pz_math::clamp_i32(in_cell(images.get_min_x(), cell_x), min_x, max_x),
            pz_math::clamp_i32(in_cell(images.get_min_y(), cell_y), min_y, max_y),
            pz_math::clamp_i32(in_cell(images.get_max_x(), cell_x), min_x, max_x + 1),
            pz_math::clamp_i32(in_cell(images.get_max_y(), cell_y), min_y, max_y + 1),
        ];
        let tiles = (b[1]..=b[3]).flat_map(|pty| (b[0]..=b[2]).flat_map(move |ptx| [ptx, pty]));
        let xy: Vec<i32> = tiles.collect();
        self.draw_tiles(r, images, ptz1, clip, b, &xy, fill);
    }

    /// What renderImagePyramid and drawImagePyramid share: the tiles `xy` (inside the tile bounds `b`) that are
    /// ready, then for each tile not drawn the lower-resolution tile that covers it, cut to the tile; all of it cut to
    /// `clip`. NOT PORTED: the `TileGrid` outlines.
    #[allow(clippy::too_many_arguments)]
    fn draw_tiles(
        &mut self,
        r: &WorldMapRenderer,
        images: &mut WorldMapImages,
        ptz1: i32,
        clip: [i32; 4],
        b: [i32; 4],
        xy: &[i32],
        rgba: [f32; 4],
    ) {
        let world_scale = f64::from(self.world_scale);
        let meters_per_tile = images.get_pyramid().calculate_meters_per_tile(ptz1);
        let tile_span_x = b[2].wrapping_sub(b[0]).wrapping_add(1);
        let tile_span_y = b[3].wrapping_sub(b[1]).wrapping_add(1);
        let n = (tile_span_x.max(0) as usize) * (tile_span_y.max(0) as usize);
        if self.rendered_tiles.len() < n {
            self.rendered_tiles = vec![0; n];
        }
        self.rendered_tiles.fill(0);
        let [cx1, cy1, cx2, cy2] = clip.map(f64::from);
        let (center_x, center_y) = (
            f64::from(self.center_world_x),
            f64::from(self.center_world_y),
        );
        let clamp = |v: f64, lo: f64, hi: f64| {
            if v < lo {
                lo
            } else if v > hi {
                hi
            } else {
                v
            }
        };
        let min_x = f64::from(images.get_min_x());
        let min_y = f64::from(images.get_min_y());
        let mut i = 0;
        while i + 1 < xy.len() {
            let (ptx, pty) = (xy[i], xy[i + 1]);
            i += 2;
            let idx = ((ptx - b[0]) + (pty - b[1]) * tile_span_x) as usize;
            if !images.get_pyramid().is_valid_tile(ptx, pty, ptz1) {
                continue;
            }
            self.rendered_tiles[idx] |= 1;
            let texture = images
                .get_pyramid_mut()
                .get_texture(ptx, pty, ptz1)
                .filter(|t| t.is_ready())
                .and_then(|t| t.texture_path.clone());
            let Some(texture) = texture else { continue };
            let wx1 = min_x + f64::from(ptx) * meters_per_tile;
            let wy1 = min_y + f64::from(pty) * meters_per_tile;
            let wx2 = wx1 + meters_per_tile;
            let wy2 = wy1 + meters_per_tile;
            let wx1c = clamp(wx1, cx1, cx2);
            let wy1c = clamp(wy1, cy1, cy2);
            let wx2c = clamp(wx2, cx1, cx2);
            let wy2c = clamp(wy2, cy1, cy2);
            // drawImagePyramid's test; renderImagePyramid draws such a tile as an empty quad
            if wx2c <= wx1c || wy2c <= wy1c {
                self.rendered_tiles[idx] |= 2;
                continue;
            }
            let sx = |w: f64| (w - center_x) * world_scale;
            let sy = |w: f64| (w - center_y) * world_scale;
            let pts = [
                [sx(wx1c), sy(wy1c)],
                [sx(wx2c), sy(wy1c)],
                [sx(wx2c), sy(wy2c)],
                [sx(wx1c), sy(wy2c)],
            ];
            let u = |w: f64| (w - wx1) / meters_per_tile;
            let v = |w: f64| (w - wy1) / meters_per_tile;
            let uvs = [
                [u(wx1c), v(wy1c)],
                [u(wx2c), v(wy1c)],
                [u(wx2c), v(wy2c)],
                [u(wx1c), v(wy2c)],
            ];
            self.add_tile(r, images.get_pyramid(), texture, pts, uvs, rgba);
            self.rendered_tiles[idx] |= 2;
        }
        let ptz = ptz1;
        for ly in 0..tile_span_y.max(0) {
            for lx in 0..tile_span_x.max(0) {
                let idx = (lx + ly * tile_span_x) as usize;
                if self.rendered_tiles[idx] & 1 == 0 || self.rendered_tiles[idx] & 2 != 0 {
                    continue;
                }
                let ptx = b[0] + lx;
                let pty = b[1] + ly;
                let Some(key) = images
                    .get_pyramid_mut()
                    .get_lower_res_texture(ptx, pty, ptz)
                else {
                    continue;
                };
                let Some(t) = images.get_pyramid().texture(&key) else {
                    continue;
                };
                let Some(texture) = t.texture_path.clone() else {
                    continue;
                };
                let (ptx1, pty1, ptz1) = (t.x, t.y, t.z);
                let mpt1 = images.get_pyramid().calculate_meters_per_tile(ptz1);
                let wx1 = min_x + f64::from(ptx1) * mpt1;
                let wy1 = min_y + f64::from(pty1) * mpt1;
                let wx2 = wx1 + mpt1;
                let wy2 = wy1 + mpt1;
                let mut wx1c = clamp(wx1, cx1, cx2);
                let mut wy1c = clamp(wy1, cy1, cy2);
                let mut wx2c = clamp(wx2, cx1, cx2);
                let mut wy2c = clamp(wy2, cy1, cy2);
                let hx1 = min_x + f64::from(ptx) * meters_per_tile;
                let hy1 = min_y + f64::from(pty) * meters_per_tile;
                let hx2 = hx1 + meters_per_tile;
                let hy2 = hy1 + meters_per_tile;
                wx1c = clamp(wx1c, hx1, hx2);
                wy1c = clamp(wy1c, hy1, hy2);
                wx2c = clamp(wx2c, hx1, hx2);
                wy2c = clamp(wy2c, hy1, hy2);
                let x1 = (wx1c - center_x) * world_scale;
                let y1 = (wy1c - center_y) * world_scale;
                let x2 = (wx2c - center_x) * world_scale;
                let y2 = (wy2c - center_y) * world_scale;
                let u1 = (wx1c - wx1) / mpt1;
                let v1 = (wy1c - wy1) / mpt1;
                let u2 = (wx2c - wx1) / mpt1;
                let v2 = (wy2c - wy1) / mpt1;
                // VBORenderer.addQuad(x1, y1, u1, v1, x2, y2, u2, v2, ...): the axis-aligned quad of the two corners
                self.add_tile(
                    r,
                    images.get_pyramid(),
                    texture,
                    [[x1, y1], [x2, y1], [x2, y2], [x1, y2]],
                    [[u1, v1], [u2, v1], [u2, v2], [u1, v2]],
                    rgba,
                );
            }
        }
    }

    fn add_rect(
        &mut self,
        r: &WorldMapRenderer,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        rgba: [f32; 4],
    ) {
        let xy = [
            self.to_ui(r, x1, y1),
            self.to_ui(r, x2, y1),
            self.to_ui(r, x2, y2),
            self.to_ui(r, x1, y2),
        ];
        self.draws.push(MapDraw::Quad {
            xy,
            rgba: [rgba; 4],
        });
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.paintAreasOutsideBounds: the map's background colour over the parts
    /// of its edge cells outside its bounds.
    pub fn paint_areas_outside_bounds(&mut self, r: &WorldMapRenderer, map: &WorldMapBounds) {
        let (min_x, min_y) = (map.get_min_x_in_squares(), map.get_min_y_in_squares());
        let (max_x, max_y) = (map.get_max_x_in_squares(), map.get_max_y_in_squares());
        let ws = self.world_scale;
        let fill = self.fill;
        let x1cell = self.render_origin_x - (min_x % 256) as f32 * ws;
        let y1cell = self.render_origin_y - (min_y % 256) as f32 * ws;
        let x2cell =
            self.render_origin_x + ((map.get_max_x_in_cells() + 1) * 256 - min_x) as f32 * ws;
        let y2cell =
            self.render_origin_y + ((map.get_max_y_in_cells() + 1) * 256 - min_y) as f32 * ws;
        if min_x % 256 != 0 {
            let x2 = self.render_origin_x;
            self.add_rect(r, x1cell, y1cell, x2, y2cell, fill);
        }
        if min_y % 256 != 0 {
            let x1 = self.render_origin_x;
            let x2 = x1 + map.get_width_in_squares() as f32 * self.world_scale;
            let y2 = self.render_origin_y;
            self.add_rect(r, x1, y1cell, x2, y2, fill);
        }
        if max_x + 1 != 0 {
            let x1 = self.render_origin_x + (max_x - min_x + 1) as f32 * ws;
            self.add_rect(r, x1, y1cell, x2cell, y2cell, fill);
        }
        if max_y + 1 != 0 {
            let x1 = self.render_origin_x;
            let y1 = self.render_origin_y + map.get_height_in_squares() as f32 * ws;
            let x2 = self.render_origin_x + map.get_width_in_squares() as f32 * ws;
            self.add_rect(r, x1, y1, x2, y2cell, fill);
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderWorldBounds: the drop shadow, then a 2-pixel grey outline.
    pub fn render_world_bounds(&mut self, r: &WorldMapRenderer, map: &WorldMapBounds) {
        let x1 = self.render_origin_x;
        let y1 = self.render_origin_y;
        let x2 = x1 + map.get_width_in_squares() as f32 * self.world_scale;
        let y2 = y1 + map.get_height_in_squares() as f32 * self.world_scale;
        self.render_drop_shadow(r, map);
        let grey = [0.5f32, 0.5, 0.5, 1.0];
        for (a, b) in [
            ((x1, y1), (x2, y1)),
            ((x2, y1), (x2, y2)),
            ((x2, y2), (x1, y2)),
            ((x1, y2), (x1, y1)),
        ] {
            let xy = [self.to_ui(r, a.0, a.1), self.to_ui(r, b.0, b.1)];
            self.draws.push(MapDraw::Line {
                xy,
                width: 2.0,
                rgba: grey,
            });
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderDropShadow: four triangles fading from half-transparent grey
    /// below and right of the map, `dropShadowWidth` scaled with the view (none under 2 pixels).
    fn render_drop_shadow(&mut self, r: &WorldMapRenderer, map: &WorldMapBounds) {
        let th =
            r.view.drop_shadow_width as f32 * (r.view.height as f32 / 1080.0) * self.world_scale
                / r.get_world_scale(r.get_base_zoom(map));
        if th < 2.0 {
            return;
        }
        let x1 = self.render_origin_x;
        let y1 = self.render_origin_y;
        let x2 = x1 + map.get_width_in_squares() as f32 * self.world_scale;
        let y2 = y1 + map.get_height_in_squares() as f32 * self.world_scale;
        let on = [0.5f32, 0.5, 0.5, 0.5];
        let off = [0.5f32, 0.5, 0.5, 0.0];
        let tris = [
            [(x1 + th, y2, on), (x2, y2, on), (x1 + th, y2 + th, off)],
            [
                (x2, y2, on),
                (x2 + th, y2 + th, off),
                (x1 + th, y2 + th, off),
            ],
            [(x2, y1 + th, on), (x2 + th, y1 + th, off), (x2, y2, on)],
            [
                (x2 + th, y1 + th, off),
                (x2 + th, y2 + th, off),
                (x2, y2, on),
            ],
        ];
        for t in tris {
            let xy = t.map(|(x, y, _)| self.to_ui(r, x, y));
            self.draws.push(MapDraw::Triangle {
                xy,
                rgba: t.map(|(_, _, c)| c),
            });
        }
    }
}
