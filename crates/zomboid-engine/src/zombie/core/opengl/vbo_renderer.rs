//! zombie.core.opengl.VBORenderer: the runs of coloured, textured or shaded vertices the world map, its streets and
//! its symbols queue. The original writes them into GL buffers and `flush` draws them on the render thread; here the
//! runs are kept as data and handed to the UI's sprite stream as one generic draw (`bake`).
//! NOT PORTED: the depth and normal formats, the solids (box, cylinder, disk, torus, AABB), `setOffset`.
use std::rc::Rc;

use crate::org::joml::matrix4f::Matrix4f;

/// The GL primitive of a run: GL_LINES (1), GL_TRIANGLES (4), GL_QUADS (7)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Lines,
    Triangles,
    Quads,
}

/// The shader program of a run and its uniforms (media/shaders)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RunShader {
    /// VBORenderer's own: the vertex colour, times the texture when the run has one
    #[default]
    Default,
    /// vboRenderer_SDF (and sdf, the same fragment)
    Sdf {
        threshold: f32,
        shadow: f32,
        outline_thick: f32,
        outline_color: [f32; 4],
    },
    /// worldMapVisited
    WorldMapVisited,
    /// worldMapGrid
    WorldMapGrid { uv_offset: [f32; 2] },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunVertex {
    pub xy: [f32; 2],
    pub uv: [f32; 2],
    pub rgba: [f32; 4],
}

/// Where a run's texture comes from
#[derive(Clone, Debug, PartialEq)]
pub enum RunTexture {
    /// A TextureID's path
    Path(String),
    /// WorldMapVisited's own RGBA texture: its pixels, their serial number (it grows when they change) and size
    Pixels {
        rgba: Rc<Vec<u8>>,
        serial: u64,
        width: i32,
        height: i32,
    },
}

/// zombie.core.opengl.VBORenderer.Run
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub mode: Mode,
    pub line_width: f32,
    pub texture: Option<RunTexture>,
    /// GL_NEAREST is 9728, GL_LINEAR 9729; 0 leaves the texture's own (linear)
    pub min_filter: i32,
    pub mag_filter: i32,
    /// GL_REPEAT is 10497, GL_CLAMP_TO_EDGE 33071; 0 leaves the texture's own (clamped)
    pub clamp_s: i32,
    pub clamp_t: i32,
    pub shader: RunShader,
    /// projection * modelview, when cmdPushAndLoadMatrix replaced the map's own
    pub matrix: Option<Matrix4f>,
    pub vertices: Vec<RunVertex>,
}

/// zombie.core.opengl.VBORenderer: the queued runs, in order
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VBORenderer {
    pub runs: Vec<Run>,
    current: Option<Run>,
    matrix: Option<Matrix4f>,
}

impl VBORenderer {
    /// zombie.core.opengl.VBORenderer.startRun
    pub fn start_run(&mut self) {
        self.end_run();
        self.current = Some(Run {
            matrix: self.matrix,
            ..Run::default()
        });
    }

    /// zombie.core.opengl.VBORenderer.endRun
    pub fn end_run(&mut self) {
        if let Some(run) = self.current.take() {
            if !run.vertices.is_empty() {
                self.runs.push(run);
            }
        }
    }

    /// The matrix the runs started from here on are drawn with (cmdPushAndLoadMatrix of GL_PROJECTION and
    /// GL_MODELVIEW, multiplied); `None` pops back to the map's own.
    pub fn set_matrix(&mut self, matrix: Option<Matrix4f>) {
        self.matrix = matrix;
    }

    /// zombie.core.opengl.VBORenderer.currentRun; the setters throw a NullPointerException without one, here they
    /// start one
    fn run(&mut self) -> &mut Run {
        let matrix = self.matrix;
        self.current.get_or_insert_with(|| Run {
            matrix,
            ..Run::default()
        })
    }

    /// zombie.core.opengl.VBORenderer.setMode
    pub fn set_mode(&mut self, mode: Mode) {
        self.run().mode = mode;
    }

    /// zombie.core.opengl.VBORenderer.setLineWidth
    pub fn set_line_width(&mut self, width: f32) {
        self.run().line_width = width;
    }

    /// zombie.core.opengl.VBORenderer.setTextureID
    pub fn set_texture_id(&mut self, texture: RunTexture) {
        self.run().texture = Some(texture);
    }

    /// zombie.core.opengl.VBORenderer.setMinMagFilters
    pub fn set_min_mag_filters(&mut self, min_filter: i32, mag_filter: i32) {
        let run = self.run();
        run.min_filter = min_filter;
        run.mag_filter = mag_filter;
    }

    /// zombie.core.opengl.VBORenderer.setClampST
    pub fn set_clamp_st(&mut self, s: i32, t: i32) {
        let run = self.run();
        run.clamp_s = s;
        run.clamp_t = t;
    }

    /// zombie.core.opengl.VBORenderer.setShaderProgram with the uniforms of the cmdShader calls after it
    pub fn set_shader(&mut self, shader: RunShader) {
        self.run().shader = shader;
    }

    /// zombie.core.opengl.VBORenderer.addElement(x, y, z, u, v, r, g, b, a)
    pub fn add_element_uv(&mut self, x: f32, y: f32, u: f32, v: f32, rgba: [f32; 4]) {
        self.run().vertices.push(RunVertex {
            xy: [x, y],
            uv: [u, v],
            rgba,
        });
    }

    /// zombie.core.opengl.VBORenderer.addElement(x, y, z, r, g, b, a)
    pub fn add_element(&mut self, x: f32, y: f32, rgba: [f32; 4]) {
        self.add_element_uv(x, y, 0.0, 0.0, rgba);
    }

    /// zombie.core.opengl.VBORenderer.addLine
    pub fn add_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgba: [f32; 4]) {
        self.add_element(x0, y0, rgba);
        self.add_element(x1, y1, rgba);
    }

    /// zombie.core.opengl.VBORenderer.addRectOutline
    pub fn add_rect_outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgba: [f32; 4]) {
        self.add_line(x0, y0, x1, y0, rgba);
        self.add_line(x1, y0, x1, y1, rgba);
        self.add_line(x1, y1, x0, y1, rgba);
        self.add_line(x0, y1, x0, y0, rgba);
    }

    /// zombie.core.opengl.VBORenderer.addTriangle(x0..z2, r, g, b, a)
    pub fn add_triangle(&mut self, p: [[f32; 2]; 3], rgba: [f32; 4]) {
        for [x, y] in p {
            self.add_element(x, y, rgba);
        }
    }

    /// zombie.core.opengl.VBORenderer.addQuad(x0, y0, x1, y1, z, r, g, b, a)
    pub fn add_quad_xy(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgba: [f32; 4]) {
        self.add_quad(
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            [[0.0; 2]; 4],
            rgba,
        );
    }

    /// zombie.core.opengl.VBORenderer.addQuad with four corners and their UVs: four lines, two triangles (0-1-3 and
    /// 1-2-3) or a quad by the run's mode
    pub fn add_quad(&mut self, p: [[f32; 2]; 4], uv: [[f32; 2]; 4], rgba: [f32; 4]) {
        match self.run().mode {
            Mode::Lines => {
                for i in 0..4 {
                    let (a, b) = (p[i], p[(i + 1) % 4]);
                    self.add_line(a[0], a[1], b[0], b[1], rgba);
                }
            }
            Mode::Triangles => {
                for i in [0, 1, 3, 1, 2, 3] {
                    self.add_element_uv(p[i][0], p[i][1], uv[i][0], uv[i][1], rgba);
                }
            }
            Mode::Quads => {
                for i in 0..4 {
                    self.add_element_uv(p[i][0], p[i][1], uv[i][0], uv[i][1], rgba);
                }
            }
        }
    }

    /// zombie.core.opengl.VBORenderer.addLineWithThickness: a quad around the segment
    pub fn add_line_with_thickness(
        &mut self,
        [x0, y0]: [f32; 2],
        [x1, y1]: [f32; 2],
        thickness: f32,
        rgba: [f32; 4],
    ) {
        // tempVector3f_1.normalize() crossed with (0, 0, 1)
        let (dx, dy) = (x1 - x0, y1 - y0);
        let inv = 1.0f32 / ((dx * dx + (dy * dy + 0.0f32)) as f64).sqrt() as f32;
        let (nx, ny) = (dx * inv, dy * inv);
        let (vx, vy) = (ny * thickness, -nx * thickness);
        self.add_quad(
            [
                [x0 - vx / 2.0, y0 - vy / 2.0],
                [x0 + vx / 2.0, y0 + vy / 2.0],
                [x1 + vx / 2.0, y1 + vy / 2.0],
                [x1 - vx / 2.0, y1 - vy / 2.0],
            ],
            [[0.0; 2]; 4],
            rgba,
        );
    }

    /// zombie.core.opengl.VBORenderer.flush: takes the queued runs with their vertices through `to_ui` (a run's
    /// matrix, the vertex), ready for the UI's sprite stream.
    pub fn bake(
        &mut self,
        to_ui: impl Fn(Option<&Matrix4f>, [f32; 2]) -> [f32; 2],
    ) -> Rc<Vec<Run>> {
        self.end_run();
        let mut runs = std::mem::take(&mut self.runs);
        for run in &mut runs {
            for v in &mut run.vertices {
                v.xy = to_ui(run.matrix.as_ref(), v.xy);
            }
        }
        Rc::new(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quad_follows_the_mode_of_its_run() {
        let corners = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]];
        for (mode, count) in [(Mode::Lines, 8), (Mode::Triangles, 6), (Mode::Quads, 4)] {
            let mut v = VBORenderer::default();
            v.start_run();
            v.set_mode(mode);
            v.add_quad(corners, [[0.0; 2]; 4], [1.0; 4]);
            v.end_run();
            assert_eq!(v.runs[0].vertices.len(), count);
        }
    }

    #[test]
    fn an_empty_run_is_not_drawn_and_bake_moves_the_vertices() {
        let mut v = VBORenderer::default();
        v.start_run();
        v.end_run();
        v.start_run();
        v.set_mode(Mode::Lines);
        v.add_line(1.0, 2.0, 3.0, 4.0, [1.0; 4]);
        let runs = v.bake(|_, [x, y]| [x + 10.0, y + 20.0]);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].vertices[1].xy, [13.0, 24.0]);
        assert!(v.runs.is_empty());
    }

    #[test]
    fn a_thick_line_is_a_quad_as_wide_as_asked() {
        let mut v = VBORenderer::default();
        v.start_run();
        v.set_mode(Mode::Quads);
        v.add_line_with_thickness([0.0, 0.0], [10.0, 0.0], 4.0, [1.0; 4]);
        v.end_run();
        let ys: Vec<f32> = v.runs[0].vertices.iter().map(|p| p.xy[1]).collect();
        assert_eq!(ys, [2.0, -2.0, -2.0, 2.0]);
    }
}
