//! zombie.worldMap.WorldMapRenderer.Drawer, what it draws of the map's data through the style's layers: the visible
//! cells, the features each layer's filter takes, the filled polygons (plain or textured), the texture and pyramid
//! layers and the cell grids.
//! NOT PORTED: the debug overlays (zones, zombie intensity, biomes, animals, stories, water flow, visible cells and
//! tiles), `wireframe`, and the line layers' `drawLineString`, which in 42.23 only fills an array nothing draws.
use std::rc::Rc;

use super::rasterize;
use super::styles::{eval_float, eval_texture_stop, LayerKind, StyleLayer};
use super::ui_world_map::WorldMapRenderer;
use super::world_map_data::{WorldMapDataCache, WorldMapProperties};
use super::world_map_images::WorldMapImagesCache;
use super::world_map_renderer::{Drawer, MapDraw, WorldMapBounds};
use super::world_map_visited::WorldMapVisited;
use crate::zombie::core::math::pz_math::{self, clamp};
use crate::zombie::core::opengl::vbo_renderer::{Mode, RunTexture};
use crate::zombie::iso::map_files::MapFiles;

const GL_NEAREST: i32 = 9728;
const GL_REPEAT: i32 = 10497;

/// What fillPolygon, drawTexture and drawTextureTiled read of a Texture
#[derive(Clone, Debug, PartialEq)]
pub struct MapTexture {
    /// The path of its TextureID
    pub path: String,
    pub width: i32,
    pub height: i32,
}

/// What the Drawer reads besides the view: the map's data and images, its style, the visited cells
pub struct MapContent<'a> {
    pub layers: &'a [Rc<StyleLayer>],
    pub data: &'a mut WorldMapDataCache,
    /// WorldMap.data, WorldMap.images: absolute names, in order
    pub data_names: &'a [String],
    pub images: &'a mut WorldMapImagesCache,
    pub image_names: &'a [String],
    /// MapFiles.getCurrentMapFiles
    pub map_files: &'a [MapFiles],
    /// WorldMapRenderer.visited: `None` unless HideUnvisited
    pub visited: Option<&'a WorldMapVisited>,
    /// `Texture.getSharedTexture`
    pub texture: &'a dyn Fn(&str) -> Option<MapTexture>,
}

/// The filter of a line or polygon layer (WorldMapStyleV1's addLineLayer and addPolygonLayer) on a property set
fn filter(layer: &StyleLayer, properties: &WorldMapProperties) -> bool {
    let f = layer.filter.borrow();
    let (Some(key), Some(value)) = (&f.0, &f.1) else {
        return false;
    };
    match properties.get(key.as_str()) {
        Some(_) if layer.kind == LayerKind::Polygon && value == "*" => true,
        Some(v) => **v == **value,
        None => false,
    }
}

/// zombie.worldMap.WorldMapRenderer.Drawer.triangleArea
fn triangle_area(p: [f32; 6]) -> f32 {
    let [x0, y0, x1, y1, x2, y2] = p;
    // org.joml.Vector2f.length(x, y)
    let length = |x: f32, y: f32| f64::from(x * x + y * y).sqrt() as f32;
    let a = length(x1 - x0, y1 - y0);
    let b = length(x2 - x1, y2 - y1);
    let c = length(x0 - x2, y0 - y2);
    let s = (a + b + c) / 2.0;
    f64::from(s * (s - a) * (s - b) * (s - c)).sqrt() as f32
}

/// The `delta` fillPolygon looks a road's grown triangles up by
fn delta_at(zoom_f: f32) -> f64 {
    match f64::from(zoom_f) {
        z if z <= 11.5 => 18.0,
        z if z <= 12.0 => 12.0,
        z if z <= 12.5 => 8.0,
        z if z <= 13.0 => 4.0,
        z if z <= 13.5 => 2.0,
        z if z <= 14.0 => 1.0,
        _ => 0.0,
    }
}

impl Drawer {
    /// The first part of zombie.worldMap.WorldMapRenderer.Drawer.renderInternal: the image pyramids, the visible
    /// cells and what the style's layers draw of them.
    pub fn render_content(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        c: &mut MapContent,
    ) {
        if r.get_boolean("ImagePyramid") {
            self.render_image_pyramids(r, map, c);
        }
        self.calculate_visible_cells(r, map);
        if r.get_boolean("Features") {
            self.render_cell_features(r, map, c);
        } else {
            self.render_non_cell_features(r, map, c);
        }
        self.flush_runs(r);
    }

    /// zombie.core.opengl.VBORenderer.flush: the queued runs, in the window's pixels, after what was drawn before
    pub fn flush_runs(&mut self, r: &WorldMapRenderer) {
        let mut vbo = std::mem::take(&mut self.vbo);
        let (x, y) = (self.x as f32, self.y as f32);
        let runs = vbo.bake(|matrix, p| {
            let mvp = matrix.unwrap_or(&self.model_view_projection);
            let ui = r.scene_to_ui(p[0], p[1], 0.0, mvp);
            [x + ui[0], y + (self.height as f32 - ui[1])]
        });
        if !runs.is_empty() {
            self.draws.push(MapDraw::Runs(runs));
        }
        self.vbo = vbo;
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderImagePyramids: with a pyramid layer in the style that layer
    /// draws them, and only the tiles it needs are asked for here.
    fn render_image_pyramids(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        c: &mut MapContent,
    ) {
        // hasAnyImagePyramidStyleLayers
        if c.layers.iter().any(|l| l.kind == LayerKind::Pyramid) {
            for name in c.image_names {
                if self.find_pyramid_style_layer(c.layers, name).is_none() {
                    continue;
                }
                self.calculate_visible_cells(r, map);
                if let Some(images) = c.images.get_mut(name) {
                    let zoom = self.get_zoom_adjusted_for_pyramid_scale(self.zoom_f, images) as f32;
                    let ptz = images.get_zoom(zoom);
                    images
                        .get_pyramid_mut()
                        .calculate_required_tiles_for_cells(&self.rasterize_xy, ptz);
                }
            }
        } else {
            for name in c.image_names.iter().rev() {
                self.render_styled_pyramid(r, map, c.images, c.layers, name);
            }
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.findPyramidStyleLayer: the first visible layer of those images, else
    /// the last one
    fn find_pyramid_style_layer(
        &self,
        layers: &[Rc<StyleLayer>],
        images: &str,
    ) -> Option<Rc<StyleLayer>> {
        let mut found = None;
        for layer in layers.iter().filter(|l| draws_images(l, images)) {
            // WorldMapPyramidStyleLayer.isVisible
            if layer.eval_fill(self.zoom_f)[3] > 0.0 {
                return Some(layer.clone());
            }
            found = Some(layer.clone());
        }
        found
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderImagePyramid with the colour its style layer gives it
    fn render_styled_pyramid(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        images: &mut WorldMapImagesCache,
        layers: &[Rc<StyleLayer>],
        name: &str,
    ) {
        let layer = self.find_pyramid_style_layer(layers, name);
        let fill = layer.map(|l| l.eval_fill(self.zoom_f));
        self.flush_runs(r);
        if let Some(images) = images.get_mut(name) {
            self.render_image_pyramid(r, map, images, fill);
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.calculateVisibleCells with rasterizeCellsCallback
    fn calculate_visible_cells(&mut self, r: &WorldMapRenderer, map: &WorldMapBounds) {
        let mut xy = std::mem::take(&mut self.rasterize_xy);
        xy.clear();
        let (min_x, max_x) = (map.min_x / 256, map.get_max_x_in_cells());
        let (min_y, max_y) = (map.min_y / 256, map.get_max_y_in_cells());
        if 1.0 / self.world_scale > 100.0 {
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    xy.extend([x, y]);
                }
            }
        } else {
            let (w, h) = (self.width as f32, self.height as f32);
            let world = |x, y| {
                (
                    self.ui_to_world_x(r, x, y) / 256.0,
                    self.ui_to_world_y(r, x, y) / 256.0,
                )
            };
            let (tl, tr, br, bl) = (world(0.0, 0.0), world(w, 0.0), world(w, h), world(0.0, h));
            let corners = |mult: i32| {
                let m = mult as f32;
                let t = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
                    [a.0 / m, a.1 / m, b.0 / m, b.1 / m, c.0 / m, c.1 / m]
                };
                (t(bl, br, tr), t(tr, tl, bl))
            };
            let mut mult = 1;
            loop {
                let (t1, t2) = corners(mult);
                if triangle_area(t1) + triangle_area(t2) > 80.0 {
                    mult += 1;
                } else {
                    break;
                }
            }
            let set = &mut self.rasterize_set;
            set.clear();
            let width_in_cells = max_x - min_x + 1;
            let mut callback = |start_x: i32, start_y: i32| {
                let set_id = start_x.wrapping_add(start_y.wrapping_mul(width_in_cells));
                if set.contains(&set_id) {
                    return;
                }
                for y in start_y * mult..start_y * mult + mult {
                    for x in start_x * mult..start_x * mult + mult {
                        if x >= min_x && x <= max_x && y >= min_y && y <= max_y {
                            set.insert(set_id);
                            xy.extend([x, y]);
                        }
                    }
                }
            };
            let (t1, t2) = corners(mult);
            for t in [t1, t2] {
                rasterize::scan_triangle(
                    t[0],
                    t[1],
                    t[2],
                    t[3],
                    t[4],
                    t[5],
                    -1000,
                    1000,
                    &mut callback,
                );
            }
        }
        self.rasterize_xy = xy;
    }

    /// The cells of `rasterizeXy` the player has not to discover first
    fn cells_to_draw(&self, visited: Option<&WorldMapVisited>) -> Vec<(i32, i32)> {
        let cells = self
            .rasterize_xy
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| (c[0], c[1]));
        cells
            .filter(|&(x, y)| visited.is_none_or(|v| v.is_cell_visible(x, y)))
            .collect()
    }

    /// `renderCellX` and `renderCellY`
    fn set_render_cell(&mut self, map: &WorldMapBounds, x: i32, y: i32) {
        self.render_cell_x = self.render_origin_x + (x * 256 - map.min_x) as f32 * self.world_scale;
        self.render_cell_y = self.render_origin_y + (y * 256 - map.min_y) as f32 * self.world_scale;
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.filterFeatures and renderCellFeatures: each layer, over the visible
    /// cells, draws the features its filter takes. The original first lists them by layer and cell; the order is the
    /// same. Features with equal properties share one set, so a layer's filter is asked once for each set.
    fn render_cell_features(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        c: &mut MapContent,
    ) {
        let cells = self.cells_to_draw(c.visited);
        for name in c.data_names {
            let Some(data) = c.data.get_mut(name) else {
                continue;
            };
            for &(x, y) in &cells {
                let Some(cell) = data.get_cell(x, y) else {
                    continue;
                };
                let cell = &mut data.cells[cell];
                if cell.features.is_empty() || cell.priority != -1 {
                    continue;
                }
                let priority = c.map_files.iter().position(|m| {
                    let dir = data.relative_file_name.strip_prefix("media/maps/");
                    dir.is_some_and(|d| d.starts_with(&m.map_directory_name))
                });
                cell.priority = priority.map_or(-1, |p| p as i32);
            }
        }
        let layers = c.layers;
        for layer in layers {
            if layer.min_zoom.get() > self.zoom_f {
                continue;
            }
            match layer.kind {
                LayerKind::Line | LayerKind::Text => {}
                LayerKind::Polygon => self.render_polygon_layer(map, c, layer, &cells),
                LayerKind::Pyramid => {
                    // WorldMapPyramidStyleLayer.renderVisibleCells
                    for name in c.image_names.iter().rev() {
                        if draws_images(layer, name) {
                            self.render_styled_pyramid(r, map, c.images, layers, name);
                        }
                    }
                }
                LayerKind::Texture => self.render_texture_layer(map, c, layer, None),
            }
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderVisibleCells(WorldMapStyleLayer) with
    /// zombie.worldMap.styles.WorldMapPolygonStyleLayer.render
    fn render_polygon_layer(
        &mut self,
        map: &WorldMapBounds,
        c: &mut MapContent,
        layer: &StyleLayer,
        cells: &[(i32, i32)],
    ) {
        let fill = layer.eval_fill(self.zoom_f);
        if fill[3] < 0.01 {
            return;
        }
        let scale = eval_float(self.zoom_f, &layer.floats.borrow(), 1.0);
        let stops = layer.texture.borrow();
        let stop = eval_texture_stop(self.zoom_f, &stops);
        let texture = stop
            .and_then(|s| s.texture_path.as_deref())
            .and_then(|p| (c.texture)(p));
        let one_pixel_per_square = stop.is_none_or(|s| s.scaling == "IsoGridSquare");
        let mut takes: Vec<Vec<bool>> = Vec::new();
        for name in c.data_names {
            let data = c.data.get(name);
            let sets = data.map(|d| d.properties.iter().map(|p| filter(layer, p)).collect());
            takes.push(sets.unwrap_or_default());
        }
        for &(x, y) in cells {
            self.set_render_cell(map, x, y);
            for (name, takes) in c.data_names.iter().zip(&takes) {
                if !takes.contains(&true) {
                    continue;
                }
                let Some(data) = c.data.get_mut(name) else {
                    continue;
                };
                let Some(cell) = data.get_cell(x, y) else {
                    continue;
                };
                for feature in 0..data.cells[cell].features.len() {
                    let f = &data.cells[cell].features[feature];
                    if !f.has_polygon() || !takes[f.properties as usize] {
                        continue;
                    }
                    let highway = data.properties[f.properties as usize].contains_key("highway");
                    let target = (&mut data.cells[cell], feature);
                    if let Some(t) = &texture {
                        let scaling = (scale, one_pixel_per_square);
                        self.fill_polygon_textured(target, fill, t, scaling, c.map_files);
                    } else {
                        self.fill_polygon(target, fill, highway, c.map_files);
                    }
                }
            }
        }
    }

    /// The start both fillPolygon share: the polygon's triangles, made the first time (at most 501 in a frame);
    /// false when there are none
    fn triangulated(
        &mut self,
        (cell, feature): (&mut super::world_map_data::WorldMapCell, usize),
        delta: Option<&[f64]>,
        map_files: &[MapFiles],
    ) -> bool {
        let Some(g) = &cell.features[feature].geometry else {
            return false;
        };
        if g.failed_to_triangulate {
            return false;
        }
        if g.first_index == -1 {
            if self.triangulations_this_frame > 500 {
                return false;
            }
            self.triangulations_this_frame += 1;
            cell.triangulate(feature, delta, map_files);
            if let Some(g) = &mut cell.features[feature].geometry {
                if g.index_count <= 0 {
                    g.failed_to_triangulate = true;
                    return false;
                }
            }
        }
        true
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.fillPolygon(args, feature, color): a road is wider the further the
    /// view is
    fn fill_polygon(
        &mut self,
        (cell, feature): (&mut super::world_map_data::WorldMapCell, usize),
        color: [f32; 4],
        highway: bool,
        map_files: &[MapFiles],
    ) {
        let deltas = [1.0, 2.0, 4.0, 8.0, 12.0, 18.0];
        if !self.triangulated((cell, feature), highway.then_some(&deltas[..]), map_files) {
            return;
        }
        let Some(g) = &cell.features[feature].geometry else {
            return;
        };
        let delta = delta_at(self.zoom_f);
        let grown = (delta != 0.0).then(|| g.find_triangles(delta)).flatten();
        let (first, count) = match grown {
            Some(t) => (t.first_index, t.index_count),
            None => (g.first_index, g.index_count),
        };
        self.vbo.start_run();
        self.vbo.set_mode(Mode::Triangles);
        let (ox, oy, scale) = (self.render_cell_x, self.render_cell_y, self.world_scale);
        for [x, y] in cell.triangle_points(first, count) {
            self.vbo.add_element(ox + x * scale, oy + y * scale, color);
        }
        self.vbo.end_run();
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.fillPolygon(args, feature, color, texture, textureScale, scaling);
    /// `scaling` is the scale and whether it is TextureScaling.IsoGridSquare. The UVs are over the image, where the
    /// original divides by the power of two around it (the game's map textures are powers of two).
    fn fill_polygon_textured(
        &mut self,
        (cell, feature): (&mut super::world_map_data::WorldMapCell, usize),
        color: [f32; 4],
        texture: &MapTexture,
        (texture_scale, one_pixel_per_square): (f32, bool),
        map_files: &[MapFiles],
    ) {
        if !self.triangulated((cell, feature), None, map_files) {
            return;
        }
        let Some(g) = &cell.features[feature].geometry else {
            return;
        };
        let world_scale = self.world_scale;
        let coord_scale = if one_pixel_per_square {
            1.0 / texture_scale
        } else {
            world_scale / texture_scale
        };
        let (cell_x, cell_y) = (cell.x * 256, cell.y * 256);
        let min_x = (cell_x + g.bounds[0]) as f32;
        let min_y = (cell_y + g.bounds[1]) as f32;
        let tex_w = texture.width as f32 * texture_scale;
        let tex_h = texture.height as f32 * texture_scale;
        let origin_x = pz_math::floor(min_x / tex_w) * tex_w;
        let origin_y = pz_math::floor(min_y / tex_h) * tex_h;
        self.vbo.start_run();
        self.vbo.set_mode(Mode::Triangles);
        self.vbo
            .set_texture_id(RunTexture::Path(texture.path.clone()));
        self.vbo.set_min_mag_filters(GL_NEAREST, GL_NEAREST);
        self.vbo.set_clamp_st(GL_REPEAT, GL_REPEAT);
        for [x, y] in cell.triangle_points(g.first_index, g.index_count) {
            let tx = (x + cell_x as f32 - origin_x) * coord_scale;
            let ty = (y + cell_y as f32 - origin_y) * coord_scale;
            self.vbo.add_element_uv(
                self.render_cell_x + x * world_scale,
                self.render_cell_y + y * world_scale,
                tx / texture.width as f32,
                ty / texture.height as f32,
                color,
            );
        }
        self.vbo.end_run();
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderNonCellFeatures: without the Features option, only the texture
    /// and pyramid layers, cell by cell
    fn render_non_cell_features(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        c: &mut MapContent,
    ) {
        for (x, y) in self.cells_to_draw(c.visited) {
            self.set_render_cell(map, x, y);
            for layer in c.layers {
                if layer.min_zoom.get() > self.zoom_f {
                    continue;
                }
                match layer.kind {
                    LayerKind::Texture => self.render_texture_layer(map, c, layer, Some((x, y))),
                    LayerKind::Pyramid => {
                        // WorldMapPyramidStyleLayer.renderCell, Drawer.drawImagePyramid(cellX, cellY, fileName, fill)
                        let fill = layer.eval_fill(self.zoom_f);
                        if fill[3] < 0.01 {
                            continue;
                        }
                        let name = c.image_names.iter().find(|n| draws_images(layer, n));
                        if let Some(images) = name.and_then(|n| c.images.get_mut(n)) {
                            self.flush_runs(r);
                            self.draw_image_pyramid(r, map, images, (x, y), fill);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// zombie.worldMap.styles.WorldMapTextureStyleLayer.renderVisibleCells, and renderCell for one `cell`
    fn render_texture_layer(
        &mut self,
        map: &WorldMapBounds,
        c: &MapContent,
        layer: &StyleLayer,
        cell: Option<(i32, i32)>,
    ) {
        if layer.use_world_bounds.get() {
            layer
                .world
                .set([map.min_x, map.min_y, map.max_x + 1, map.max_y + 1]);
        }
        let fill = layer.eval_fill(self.zoom_f);
        if fill[3] < 0.01 {
            return;
        }
        let stops = layer.texture.borrow();
        let path = eval_texture_stop(self.zoom_f, &stops).and_then(|s| s.texture_path.as_deref());
        let Some(texture) = path.and_then(|p| (c.texture)(p)) else {
            return;
        };
        let world = layer.world.get();
        let quad = match (layer.tile.get(), cell) {
            (true, cell) => self.texture_tiled(&texture, world, cell),
            (false, None) => Some(self.texture_whole(world)),
            (false, Some(cell)) => self.texture_in_cell(world, cell),
        };
        let Some(([x1, y1, x2, y2], [u0, v0, u1, v1])) = quad else {
            return;
        };
        self.vbo.start_run();
        self.vbo.set_mode(Mode::Quads);
        self.vbo.set_texture_id(RunTexture::Path(texture.path));
        self.vbo.set_min_mag_filters(GL_NEAREST, GL_NEAREST);
        if layer.tile.get() {
            self.vbo.set_clamp_st(GL_REPEAT, GL_REPEAT);
        }
        self.vbo.add_quad(
            [[x1, y1], [x2, y1], [x2, y2], [x1, y2]],
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            fill,
        );
        self.vbo.end_run();
    }

    /// The scene rectangle of world squares
    fn scene_rect(&self, [wx1, wy1, wx2, wy2]: [i32; 4]) -> [f32; 4] {
        let ws = self.world_scale;
        let x1 = (wx1 as f32 - self.center_world_x) * ws;
        let y1 = (wy1 as f32 - self.center_world_y) * ws;
        [
            x1,
            y1,
            x1 + (wx2 - wx1) as f32 * ws,
            y1 + (wy2 - wy1) as f32 * ws,
        ]
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.drawTexture(texture, fill, worldX1, worldY1, worldX2, worldY2): the
    /// quad's corners and its UVs
    fn texture_whole(&self, world: [i32; 4]) -> ([f32; 4], [f32; 4]) {
        (self.scene_rect(world), [0.0, 0.0, 1.0, 1.0])
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.drawTexture(..., cellX, cellY): it clamps the scene coordinates to the
    /// cell's NUMBER, as the original does
    fn texture_in_cell(
        &self,
        world: [i32; 4],
        (cx, cy): (i32, i32),
    ) -> Option<([f32; 4], [f32; 4])> {
        let ws = self.world_scale;
        let [x1, y1, x2, y2] = self.scene_rect(world);
        let (cx, cy) = (cx as f32, cy as f32);
        let x = |v| clamp(v, cx, cx + 256.0 * ws);
        let y = |v| clamp(v, cy, cy + 256.0 * ws);
        let (x1c, y1c, x2c, y2c) = (x(x1), y(y1), x(x2), y(y2));
        if x1c >= x2c || y1c >= y2c {
            return None;
        }
        let (w, h) = ((world[2] - world[0]) as f32, (world[3] - world[1]) as f32);
        let uv = [
            (x1c - x1) / ws / w,
            (y1c - y1) / ws / h,
            (x2c - x1) / ws / w,
            (y2c - y1) / ws / h,
        ];
        Some(([x1c, y1c, x2c, y2c], uv))
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.drawTextureTiled, over the whole rectangle or one cell of it
    fn texture_tiled(
        &self,
        texture: &MapTexture,
        world: [i32; 4],
        cell: Option<(i32, i32)>,
    ) -> Option<([f32; 4], [f32; 4])> {
        let (tile_w, tile_h) = (texture.width, texture.height);
        let world_f = world.map(|v| v as f32);
        // the cells it covers, the last one included
        let (cx1, cy1, cx2, cy2) = match cell {
            Some((cx, cy)) => {
                if cx * 256 >= world[2]
                    || (cx + 1) * 256 <= world[0]
                    || cy * 256 >= world[3]
                    || (cy + 1) * 256 <= world[1]
                {
                    return None;
                }
                (cx as f32, cy as f32, cx as f32, cy as f32)
            }
            None => {
                let c = world_f.map(|v| pz_math::floor(v / 256.0));
                (c[0], c[1], c[2], c[3])
            }
        };
        // from the tile the first cell starts in to the end of the one the last cell ends in, cut to the cells, then
        // to the rectangle
        let span = |c1: f32, c2: f32, tile: i32, w1: f32, w2: f32| {
            let t = tile as f32;
            let v1 = (pz_math::floor(c1 * 256.0 / t) * t) as i32;
            let end = (c2 + 1.0) * 256.0;
            let v2 = v1 + f64::from((end - v1 as f32) / t).ceil() as i32 * tile;
            let cut = |v: i32| clamp(clamp(v as f32, c1 * 256.0, end), w1, w2);
            (cut(v1), cut(v2))
        };
        let (x1, x2) = span(cx1, cx2, tile_w, world_f[0], world_f[2]);
        let (y1, y2) = span(cy1, cy2, tile_h, world_f[1], world_f[3]);
        let ws = self.world_scale;
        let uv = [
            (x1 - world_f[0]) / tile_w as f32,
            (y1 - world_f[1]) / tile_h as f32,
            (x2 - world_f[0]) / tile_w as f32,
            (y2 - world_f[1]) / tile_h as f32,
        ];
        let xy = [
            (x1 - self.center_world_x) * ws,
            (y1 - self.center_world_y) * ws,
            (x2 - self.center_world_x) * ws,
            (y2 - self.center_world_y) * ws,
        ];
        Some((xy, uv))
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderInternal's visited part: what the player has not seen is covered
    pub fn render_visited(
        &mut self,
        r: &WorldMapRenderer,
        map: &WorldMapBounds,
        v: &mut WorldMapVisited,
    ) {
        let ws = self.world_scale;
        let x = self.render_origin_x - (map.min_x - v.min_x * 256) as f32 * ws;
        let y = self.render_origin_y - (map.min_y - v.min_y * 256) as f32 * ws;
        let cells = [
            map.min_x / 256,
            map.min_y / 256,
            map.max_x / 256,
            map.max_y / 256,
        ];
        let blur = r.get_boolean("BlurUnvisited");
        v.render(&mut self.vbo, [x, y], cells, ws, blur);
        if r.get_boolean("UnvisitedGrid") {
            v.render_grid(&mut self.vbo, [x, y], cells, ws, self.zoom_f);
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderInternal's two cell grids
    pub fn render_cell_grids(&mut self, r: &WorldMapRenderer, map: &WorldMapBounds) {
        for (option, size) in [("CellGrid", 256), ("CellGrid300", 300)] {
            if r.get_boolean(option) {
                self.render_cell_grid(map, size);
            }
        }
    }

    /// zombie.worldMap.WorldMapRenderer.Drawer.renderCellGrid
    fn render_cell_grid(&mut self, map: &WorldMapBounds, size: i32) {
        let (min_x, min_y) = (map.min_x / size, map.min_y / size);
        let (max_x, max_y) = (map.max_x / size, map.max_y / size);
        let ws = self.world_scale;
        let (ox, oy) = (self.render_origin_x, self.render_origin_y);
        let ui_x = |x: i32| ox + (x * size - map.min_x) as f32 * ws;
        let ui_y = |y: i32| oy + (y * size - map.min_y) as f32 * ws;
        let (x1, y1) = (ui_x(min_x), ui_y(min_y));
        let x2 = x1 + ((max_x - min_x + 1) * size) as f32 * ws;
        let y2 = y1 + ((max_y - min_y + 1) * size) as f32 * ws;
        let grey = [0.25, 0.25, 0.25, 1.0];
        self.vbo.start_run();
        self.vbo.set_mode(Mode::Lines);
        self.vbo.set_line_width(1.0);
        for x in min_x..=max_x + 1 {
            self.vbo.add_line(ui_x(x), y1, ui_x(x), y2, grey);
        }
        for y in min_y..=max_y + 1 {
            self.vbo.add_line(x1, ui_y(y), x2, ui_y(y), grey);
        }
        self.vbo.end_run();
    }
}

/// Whether the images are the ones a pyramid layer names: `absolutePath.endsWith(File.separator + fileName)`
fn draws_images(layer: &StyleLayer, images: &str) -> bool {
    let file_name = layer.file_name.borrow();
    layer.kind == LayerKind::Pyramid
        && images
            .strip_suffix(file_name.as_deref().unwrap_or("null"))
            .is_some_and(|dir| dir.ends_with(std::path::MAIN_SEPARATOR))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn properties(list: &[(&str, &str)]) -> WorldMapProperties {
        let pairs = list.iter().map(|(k, v)| (Rc::from(*k), Rc::from(*v)));
        pairs.collect()
    }

    #[test]
    fn a_star_takes_any_value_in_a_polygon_layer_only() {
        let house = properties(&[("building", "Residential")]);
        let layer = |kind, value: &str| {
            let layer = StyleLayer::new(kind, None);
            *layer.filter.borrow_mut() = (Some("building".to_owned()), Some(value.to_owned()));
            layer
        };
        assert!(filter(&layer(LayerKind::Polygon, "*"), &house));
        assert!(!filter(&layer(LayerKind::Line, "*"), &house));
        assert!(filter(&layer(LayerKind::Line, "Residential"), &house));
        assert!(!filter(&layer(LayerKind::Polygon, "*"), &properties(&[])));
        assert!(!filter(&StyleLayer::new(LayerKind::Polygon, None), &house));
    }

    #[test]
    fn a_tiled_texture_repeats_from_the_rectangles_corner() {
        let drawer = Drawer {
            world_scale: 2.0,
            ..Drawer::default()
        };
        let texture = MapTexture {
            path: String::new(),
            width: 256,
            height: 128,
        };
        let world = [100, 0, 612, 256];
        let (xy, uv) = drawer.texture_tiled(&texture, world, None).expect("quad");
        assert_eq!(xy, [200.0, 0.0, 1224.0, 512.0]);
        assert_eq!(uv, [0.0, 0.0, 2.0, 2.0]);
        let (xy, uv) = drawer
            .texture_tiled(&texture, world, Some((1, 0)))
            .expect("quad");
        assert_eq!(xy, [512.0, 0.0, 1024.0, 512.0]);
        assert_eq!(uv, [156.0 / 256.0, 0.0, 412.0 / 256.0, 2.0]);
        assert!(drawer
            .texture_tiled(&texture, world, Some((3, 0)))
            .is_none());
    }

    #[test]
    fn a_triangles_area() {
        assert!((triangle_area([0.0, 0.0, 4.0, 0.0, 0.0, 3.0]) - 6.0).abs() < 1e-4);
    }
}
