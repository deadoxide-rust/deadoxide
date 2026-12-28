//! zombie.worldMap.streets.StreetRenderData: the glyphs, lines and highlight triangles of one frame's streets.
use super::street_lookup::StreetSet;
use super::world_map_street::{is_on_screen, CharLayout, Scratch, StreetEnv, StreetRef};
use super::world_map_streets::{get_connected_streets, StreetData};
use crate::org::joml::matrix4f::Matrix4f;
use crate::zombie::core::opengl::vbo_renderer::{Mode, RunShader, RunTexture, VBORenderer};
use crate::zombie::iso::map_files::MapFiles;
use crate::zombie::world_map::ui_world_map::UIWorldMap;

/// zombie.worldMap.streets.StreetRenderData
pub struct StreetRenderData {
    pub characters: Vec<CharLayout>,
    /// Nine floats each: x1, y1, x2, y2 (UI pixels), r, g, b, a, thickness
    pub lines: Vec<f32>,
    pub(super) polygon: Vec<f32>,
    /// x, y of each corner, in world squares
    pub triangles: Vec<f32>,
    center_world_x: f32,
    center_world_y: f32,
    world_scale: f32,
    editor: bool,
    /// `IsoMetaGrid.clipperBuffer`'s capacity
    clipper_capacity: usize,
    pub(super) scratch: Scratch,
}

impl Default for StreetRenderData {
    fn default() -> Self {
        StreetRenderData {
            characters: Vec::new(),
            lines: Vec::new(),
            polygon: Vec::new(),
            triangles: Vec::new(),
            center_world_x: 0.0,
            center_world_y: 0.0,
            world_scale: 0.0,
            editor: false,
            clipper_capacity: 3072,
            scratch: Scratch::default(),
        }
    }
}

impl StreetRenderData {
    /// zombie.worldMap.streets.StreetRenderData.init (Drawer.init's part). With the map editor on, the original draws
    /// the editor's streets: NOT PORTED (none).
    pub fn init(&mut self, env: &StreetEnv, streets: &mut StreetData, map_files: &[MapFiles]) {
        let ui = env.ui;
        let view = &ui.renderer.view;
        self.characters.clear();
        self.lines.clear();
        self.world_scale = ui.renderer.get_world_scale(view.display_zoom_f);
        self.center_world_x = view.center_world_x;
        self.center_world_y = view.center_world_y;
        self.triangles.clear();
        self.editor = ui.map_editor;
        if !ui.renderer.get_boolean("ShowStreetNames") {
            return;
        }
        if !ui.map_editor {
            let mut edits = false;
            for data in &streets.street_data {
                if data.borrow_mut().check_for_edits(env.translate) {
                    edits = true;
                }
            }
            let mut combined = streets.combined_streets.borrow_mut();
            if edits || combined.dirty.get() {
                combined.dirty.set(false);
                combined.clear();
                for data in &streets.street_data {
                    combined.combine(&mut data.borrow_mut(), env.translate);
                }
            }
            combined.render(env, self);
        }
        let Some(mouse_over) = streets.mouse_over_street.clone() else {
            return;
        };
        if ui.renderer.get_boolean("HighlightStreet") {
            self.highlight(&mouse_over, ui);
        }
        if ui.map_editor {
            self.render_obscured_cells(ui, map_files);
        }
    }

    /// The `HighlightStreet` part of init: the street under the mouse and those of its name joined to it
    fn highlight(&mut self, street: &StreetRef, ui: &UIWorldMap) {
        let capacity = &mut self.clipper_capacity;
        street.create_highlight_polygons(&mut self.polygon, &mut self.triangles, capacity);
        let mut connected = StreetSet::default();
        get_connected_streets(street, &mut connected);
        for other in &connected.list {
            if is_on_screen(other, ui) {
                other.create_highlight_polygons(&mut self.polygon, &mut self.triangles, capacity);
            }
        }
    }

    /// zombie.worldMap.streets.StreetRenderData.renderObscuredCells, with addLine
    fn render_obscured_cells(&mut self, ui: &UIWorldMap, map_files: &[MapFiles]) {
        for own in map_files {
            for cell_y in own.min_cell300_y..=own.max_cell300_y {
                for cell_x in own.min_cell300_x..=own.max_cell300_x {
                    if !own.has_cell300(cell_x, cell_y) {
                        continue;
                    }
                    for other in &map_files[..own.priority] {
                        if other.has_cell300(cell_x, cell_y) {
                            let (x1, y1) = ((cell_x * 300) as f32, (cell_y * 300) as f32);
                            let x2 = ((cell_x + 1) * 300) as f32;
                            let y2 = ((cell_y + 1) * 300) as f32;
                            for [a, b] in [
                                [(x1, y1), (x2, y1)],
                                [(x2, y1), (x2, y2)],
                                [(x2, y2), (x1, y2)],
                                [(x1, y2), (x1, y1)],
                            ] {
                                self.lines.extend([
                                    ui.api_world_to_ui_x(a.0, a.1),
                                    ui.api_world_to_ui_y(a.0, a.1),
                                    ui.api_world_to_ui_x(b.0, b.1),
                                    ui.api_world_to_ui_y(b.0, b.1),
                                    1.0,
                                    0.0,
                                    0.0,
                                    1.0,
                                    1.0,
                                ]);
                            }
                        }
                    }
                }
            }
        }
    }

    /// zombie.worldMap.streets.StreetRenderData.render: the triangles under the map's matrix (scene coordinates),
    /// then the glyphs and lines under an orthographic one of the map's size (UI pixels). A glyph without a texture
    /// (no renderer) is skipped.
    pub fn render(&self, ui: &UIWorldMap, vbor: &mut VBORenderer) {
        if !self.triangles.is_empty() {
            let a = if self.editor { 0.25 } else { 1.0 };
            vbor.start_run();
            vbor.set_mode(Mode::Triangles);
            for t in self.triangles.as_chunks::<6>().0 {
                let x = |i: usize| (t[i] - self.center_world_x) * self.world_scale;
                let y = |i: usize| (t[i] - self.center_world_y) * self.world_scale;
                vbor.add_triangle(
                    [[x(0), y(1)], [x(2), y(3)], [x(4), y(5)]],
                    [0.129_411_77, 0.336_470_63, 0.636_705_94, a],
                );
            }
            vbor.end_run();
        }
        let view = &ui.renderer.view;
        let mut projection = Matrix4f::default();
        projection.set_ortho(0.0, view.width as f32, view.height as f32, 0.0, -1.0, 1.0);
        vbor.set_matrix(Some(projection));
        // textureID and the sdf uniforms of the run in progress
        let mut current: Option<(String, [u32; 7])> = None;
        for c in &self.characters {
            let Some(image) = &c.image else {
                continue;
            };
            let image = image.borrow();
            let [r, g, b, a] = c.outline;
            let uniforms = [
                c.sdf_threshold,
                c.sdf_shadow,
                c.outline_thickness,
                r,
                g,
                b,
                a,
            ]
            .map(f32::to_bits);
            let same = current
                .as_ref()
                .is_some_and(|(path, u)| *path == image.data_path && *u == uniforms);
            if !same {
                // start_run ends the run in progress
                vbor.start_run();
                vbor.set_mode(Mode::Quads);
                vbor.set_texture_id(RunTexture::Path(image.data_path.clone()));
                vbor.set_shader(RunShader::Sdf {
                    threshold: c.sdf_threshold,
                    shadow: c.sdf_shadow,
                    outline_thick: c.outline_thickness,
                    outline_color: c.outline,
                });
                current = Some((image.data_path.clone(), uniforms));
            }
            let p = |v: [f64; 2]| [v[0] as f32, v[1] as f32];
            vbor.add_quad(
                [
                    p(c.left_top),
                    p(c.right_top),
                    p(c.right_bottom),
                    p(c.left_bottom),
                ],
                [
                    [image.x_start, image.y_start],
                    [image.x_end, image.y_start],
                    [image.x_end, image.y_end],
                    [image.x_start, image.y_end],
                ],
                c.rgba,
            );
        }
        vbor.start_run();
        vbor.set_mode(Mode::Lines);
        for l in self.lines.as_chunks::<9>().0 {
            vbor.add_line(l[0], l[1], l[2], l[3], [l[4], l[5], l[6], l[7]]);
        }
        vbor.end_run();
        vbor.set_matrix(None);
    }
}
