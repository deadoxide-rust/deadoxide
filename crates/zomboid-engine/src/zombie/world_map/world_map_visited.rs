//! zombie.worldMap.WorldMapVisited: which parts of the map a player has seen or knows (two bits per 32 x 32 square
//! unit, 8 x 8 units per cell) and its save file `map_visited.bin`.
//!
//! Ported: `setBounds`, `getInstance`'s load / known / save steps, `load` (the current format and the legacy row
//! format), the flag setters and clearers (`setVisitedInSquares` ... `clearKnownInCells`), `save` and `saveHeader`.
//! `hasFlags` with what asks it, and the drawing: the texture and the runs of `render` and `renderGrid`.
//! Not ported: the save's change rectangle, the network and per-player variants (`updatePlayer`, `processDataChunk`,
//! `receiveRequestData`).
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::zombie::core::math::pz_math;
use crate::zombie::core::opengl::vbo_renderer::{Mode, RunShader, RunTexture, VBORenderer};
use crate::zombie::core::textures::texture::smallest_encompassing_power_of_two;

/// The `IsoMetaGrid` bounds in cells that every size and clamp of this class reads (`minX`, `minY`, `maxX`, `maxY`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridBounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

/// zombie.worldMap.WorldMapVisited
#[derive(Clone, Debug)]
pub struct WorldMapVisited {
    grid: GridBounds,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    /// `byte[] visited`: two bits per unit, `getSpan()` bytes per row.
    pub visited: Vec<u8>,
    pub main_menu: bool,
    /// `color` and `gridColor`, what the unvisited part is drawn with
    pub color: [f32; 4],
    pub grid_color: [f32; 4],
    /// `updateMinX`, `updateMinY`, `updateMaxX`, `updateMaxY` of each player
    update_box: [[i32; 4]; 4],
    /// `changed`; the original also keeps the changed rectangle, here the whole texture is made again
    changed: bool,
    /// What `setBounds` fills the texture's border with: SandboxOptions' mapAllKnown (red 0, else 255)
    pub map_all_known: bool,
    /// `textureBuffer`, with a number no other content of it had
    texture: Rc<Vec<u8>>,
    texture_serial: u64,
}

/// The last `texture_serial` given
static TEXTURE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// zombie.worldMap.WorldMapVisited.HEADER_BYTES
const HEADER_BYTES: usize = 28;
/// `SliceY.SliceBuffer`'s capacity.
const SLICE_BUFFER_CAPACITY: usize = 10_485_760;

/// A `BufferedInputStream` over the file bytes: `read(b, off, len)` fills `b` with as many bytes as the file has left
/// (up to `len`) and returns the count, or -1 at the end of the file.
struct Stream<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Stream<'_> {
    fn read(&mut self, buf: &mut [u8], off: usize, len: usize) -> i64 {
        if len == 0 {
            return 0;
        }
        if self.pos >= self.data.len() {
            return -1;
        }
        let n = len.min(self.data.len() - self.pos);
        buf[off..off + n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        n as i64
    }
}

fn be_int(buf: &[u8], at: usize) -> i32 {
    i32::from_be_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

impl WorldMapVisited {
    /// zombie.worldMap.WorldMapVisited.destroy: the texture is released (PLACEHOLDER: none here), `visited = null`.
    pub fn destroy(&mut self) {
        self.visited = Vec::new();
    }

    /// zombie.worldMap.WorldMapVisited.Reset: `instance` (the static) is destroyed and set to null if it is set.
    pub fn reset(instance: &mut Option<WorldMapVisited>) {
        if let Some(visited) = instance {
            visited.destroy();
            *instance = None;
        }
    }

    /// `getWidthInCells`
    fn width_in_cells(&self) -> i32 {
        self.grid
            .max_x
            .wrapping_sub(self.grid.min_x)
            .wrapping_add(1)
    }
    /// `getHeightInCells`
    fn height_in_cells(&self) -> i32 {
        self.grid
            .max_y
            .wrapping_sub(self.grid.min_y)
            .wrapping_add(1)
    }
    /// `getSpan`
    fn span(&self) -> i32 {
        self.width_in_cells().wrapping_mul(8) / 4
    }
    /// `getVisitedLength`
    pub fn visited_length(&self) -> i32 {
        self.span()
            .wrapping_mul(self.height_in_cells())
            .wrapping_mul(8)
    }

    /// `new WorldMapVisited()` then `setBounds(metaGrid.minX, minY, maxX, maxY)`: `getInstance` before it loads.
    pub fn new(grid: GridBounds) -> Self {
        let mut v = WorldMapVisited {
            grid,
            min_x: 0,
            min_y: 0,
            max_x: 0,
            max_y: 0,
            visited: Vec::new(),
            main_menu: false,
            color: [0.858_823_54, 0.843_137_26, 0.752_941_2, 1.0],
            grid_color: [
                0.858_823_54 * 0.85,
                0.843_137_26 * 0.85,
                0.752_941_2 * 0.85,
                1.0,
            ],
            update_box: [[-1; 4]; 4],
            changed: true,
            map_all_known: false,
            texture: Rc::default(),
            texture_serial: 0,
        };
        v.set_bounds(grid.min_x, grid.min_y, grid.max_x, grid.max_y);
        v
    }

    /// `setBounds`: bounds where min exceeds max become 0 and mark the main menu; the array is sized by the grid.
    fn set_bounds(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (min_x, min_y, max_x, max_y);
        if min_x > max_x || min_y > max_y {
            max_y = 0;
            min_y = 0;
            max_x = 0;
            min_x = 0;
            self.main_menu = true;
        }
        self.min_x = min_x;
        self.min_y = min_y;
        self.max_x = max_x;
        self.max_y = max_y;
        self.visited = vec![0; self.visited_length().max(0) as usize];
    }

    /// `normalizeX`
    fn normalize_x(&self, x: i32) -> i32 {
        let x = x.wrapping_sub(self.grid.min_x.wrapping_mul(256));
        pz_math::clamp_i32(
            x,
            0,
            self.width_in_cells().wrapping_mul(256).wrapping_sub(1),
        )
    }
    /// `normalizeY`
    fn normalize_y(&self, y: i32) -> i32 {
        let y = y.wrapping_sub(self.grid.min_y.wrapping_mul(256));
        pz_math::clamp_i32(
            y,
            0,
            self.height_in_cells().wrapping_mul(256).wrapping_sub(1),
        )
    }

    /// `coordToUnit`
    fn coord_to_unit(coord: i32, is_max: bool) -> i32 {
        let mut c = coord / 32;
        if is_max && c % 32 == 0 {
            c -= 1;
        }
        c
    }

    /// `getFlags(x, y, visited)`: `b >> x % 4 * 2 & 3` on the signed byte.
    fn get_flags_unit(&self, x: i32, y: i32) -> i32 {
        let b = i32::from(self.visited[(x / 4 + y.wrapping_mul(self.span())) as usize] as i8);
        b >> (x % 4 * 2) & 3
    }

    /// `setFlags(x, y, flags, visited)` on a unit: the flags value is not masked, as in the original.
    fn set_flags_unit(&mut self, x: i32, y: i32, flags: i32) {
        let i = (x / 4 + y.wrapping_mul(self.span())) as usize;
        let b = i32::from(self.visited[i] as i8);
        let mask = 3 << (x % 4 * 2);
        let shift = x % 4 * 2;
        let b = b & !mask | flags.wrapping_shl(shift as u32);
        self.visited[i] = b as u8;
    }

    /// `setFlags(xMin, yMin, xMax, yMax, flags, visited)`: ORs the flags into every unit of the clamped region.
    pub fn set_flags(
        &mut self,
        x_min: i32,
        y_min: i32,
        x_max: i32,
        y_max: i32,
        flags: i32,
    ) -> bool {
        let x_min = self.normalize_x(x_min);
        let y_min = self.normalize_y(y_min);
        let x_max = self.normalize_x(x_max);
        let y_max = self.normalize_y(y_max);
        if x_min != x_max && y_min != y_max {
            let x_min_unit = Self::coord_to_unit(x_min, false);
            let x_max_unit = Self::coord_to_unit(x_max, true);
            let y_min_unit = Self::coord_to_unit(y_min, false);
            let y_max_unit = Self::coord_to_unit(y_max, true);
            let mut changed = false;
            for y in y_min_unit..=y_max_unit {
                for x in x_min_unit..=x_max_unit {
                    let it = self.get_flags_unit(x, y);
                    if it & flags != flags {
                        self.set_flags_unit(x, y, it | flags);
                        changed = true;
                    }
                }
            }
            self.changed |= changed;
            changed
        } else {
            false
        }
    }

    /// `clearFlags(xMin, yMin, xMax, yMax, flags)`
    pub fn clear_flags(&mut self, x_min: i32, y_min: i32, x_max: i32, y_max: i32, flags: i32) {
        let x_min = self.normalize_x(x_min);
        let y_min = self.normalize_y(y_min);
        let x_max = self.normalize_x(x_max);
        let y_max = self.normalize_y(y_max);
        if x_min != x_max && y_min != y_max {
            let x_min_unit = Self::coord_to_unit(x_min, false);
            let x_max_unit = Self::coord_to_unit(x_max, true);
            let y_min_unit = Self::coord_to_unit(y_min, false);
            let y_max_unit = Self::coord_to_unit(y_max, true);
            for y in y_min_unit..=y_max_unit {
                for x in x_min_unit..=x_max_unit {
                    let it = self.get_flags_unit(x, y);
                    if it & flags != 0 {
                        self.set_flags_unit(x, y, it & !flags);
                        self.changed = true;
                    }
                }
            }
        }
    }

    /// `setKnownInCells`
    pub fn set_known_in_cells(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.set_flags(
            min_x.wrapping_mul(256),
            min_y.wrapping_mul(256),
            max_x.wrapping_add(1).wrapping_mul(256),
            max_y.wrapping_add(1).wrapping_mul(256),
            2,
        );
    }
    /// `clearKnownInCells`
    pub fn clear_known_in_cells(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.clear_flags(
            min_x.wrapping_mul(256),
            min_y.wrapping_mul(256),
            max_x.wrapping_add(1).wrapping_mul(256),
            max_y.wrapping_add(1).wrapping_mul(256),
            2,
        );
    }
    /// `setVisitedInCells`
    pub fn set_visited_in_cells(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.set_flags(
            min_x.wrapping_mul(256),
            min_y.wrapping_mul(256),
            max_x.wrapping_mul(256),
            max_y.wrapping_mul(256),
            1,
        );
    }
    /// `clearVisitedInCells`
    pub fn clear_visited_in_cells(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.clear_flags(
            min_x.wrapping_mul(256),
            min_y.wrapping_mul(256),
            max_x.wrapping_mul(256),
            max_y.wrapping_mul(256),
            1,
        );
    }
    /// `setKnownInSquares`
    pub fn set_known_in_squares(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.set_flags(min_x, min_y, max_x, max_y, 2);
    }
    /// `clearKnownInSquares`
    pub fn clear_known_in_squares(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.clear_flags(min_x, min_y, max_x, max_y, 2);
    }
    /// `setVisitedInSquares`
    pub fn set_visited_in_squares(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.set_flags(min_x, min_y, max_x, max_y, 1);
    }
    /// `clearVisitedInSquares`
    pub fn clear_visited_in_squares(&mut self, min_x: i32, min_y: i32, max_x: i32, max_y: i32) {
        self.clear_flags(min_x, min_y, max_x, max_y, 1);
    }

    /// `forget`: the whole grid unknown and unvisited again
    pub fn forget(&mut self) {
        self.clear_known_in_cells(self.min_x, self.min_y, self.max_x, self.max_y);
        self.clear_visited_in_cells(self.min_x, self.min_y, self.max_x, self.max_y);
        self.update_box = [[-1; 4]; 4];
    }

    /// `update`'s body for one player, `players[index]` at (x, y), alive: the squares around are visited and known once
    /// the player crosses into another unit.
    pub fn update_player(&mut self, index: usize, x: f32, y: f32) {
        let (x, y) = (x as i32, y as i32);
        let min_x = x.wrapping_sub(25) / 32;
        let min_y = y.wrapping_sub(25) / 32;
        let mut max_x = x.wrapping_add(25) / 32;
        let mut max_y = y.wrapping_add(25) / 32;
        if x.wrapping_add(25) % 32 == 0 {
            max_x -= 1;
        }
        if y.wrapping_add(25) % 32 == 0 {
            max_y -= 1;
        }
        let now = [min_x, min_y, max_x, max_y];
        if now != self.update_box[index] {
            self.update_box[index] = now;
            self.set_flags(
                x.wrapping_sub(25),
                y.wrapping_sub(25),
                x.wrapping_add(25),
                y.wrapping_add(25),
                3,
            );
        }
    }

    /// zombie.worldMap.WorldMapVisited.hasFlags
    fn has_flags(&self, [x_min, y_min, x_max, y_max]: [i32; 4], flags: i32, any_ok: bool) -> bool {
        let x =
            |v: i32| pz_math::clamp_i32(v - self.min_x * 256, 0, self.width_in_cells() * 256 - 1);
        let y =
            |v: i32| pz_math::clamp_i32(v - self.min_y * 256, 0, self.height_in_cells() * 256 - 1);
        let (x_min, y_min, x_max, y_max) = (x(x_min), y(y_min), x(x_max), y(y_max));
        if x_min == x_max || y_min == y_max {
            return false;
        }
        let last = |max: i32| max / 32 - i32::from(max % 32 == 0);
        for y in y_min / 32..=last(y_max) {
            for x in x_min / 32..=last(x_max) {
                let it = self.get_flags_unit(x, y);
                if any_ok {
                    if it & flags != 0 {
                        return true;
                    }
                } else if it & flags != flags {
                    return false;
                }
            }
        }
        !any_ok
    }

    /// zombie.worldMap.WorldMapVisited.isCellVisible
    pub fn is_cell_visible(&self, cell_x: i32, cell_y: i32) -> bool {
        let (x, y) = (cell_x * 256, cell_y * 256);
        self.has_flags([x - 1, y - 1, x + 257, y + 257], 3, true)
    }

    /// zombie.worldMap.WorldMapVisited.isKnown(x1, y1, x2, y2); isKnown(x, y) is that of one point
    pub fn is_known(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> bool {
        self.has_flags([x1 - 1, y1 - 1, x2 + 1, y2 + 1], 2, true)
    }

    /// zombie.worldMap.WorldMapVisited.isVisited(x, y, x2, y2); isVisited(x, y) is that of one point
    pub fn is_visited(&self, x1: i32, y1: i32, x2: i32, y2: i32) -> bool {
        self.has_flags([x1 - 1, y1 - 1, x2 + 1, y2 + 1], 1, true)
    }

    /// zombie.worldMap.WorldMapVisited.renderMain, updateTextureData and updateVisitedTexture: a texel for each unit
    /// inside a border of one, red 0 where known, green 0 where visited
    fn update_texture(&mut self) -> RunTexture {
        let (w, h) = (self.width_in_cells() * 8, self.height_in_cells() * 8);
        let texture_w = smallest_encompassing_power_of_two(w + 2);
        let texture_h = smallest_encompassing_power_of_two(h + 2);
        if self.changed {
            self.changed = false;
            let border = if self.map_all_known { 0 } else { 255 };
            let mut rgba = [border, 255, 255, 255].repeat((texture_w * texture_h).max(0) as usize);
            for y in 0..h {
                for x in 0..w {
                    let it = self.get_flags_unit(x, y);
                    let at = ((1 + x + (1 + y) * texture_w) * 4) as usize;
                    rgba[at] = if it & 2 != 0 { 0 } else { 255 };
                    rgba[at + 1] = if it & 1 != 0 { 0 } else { 255 };
                }
            }
            self.texture = Rc::new(rgba);
            self.texture_serial = TEXTURE_SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
        }
        RunTexture::Pixels {
            rgba: self.texture.clone(),
            serial: self.texture_serial,
            width: texture_w,
            height: texture_h,
        }
    }

    /// zombie.worldMap.WorldMapVisited.render: the colour over the cells minX, minY, maxX, maxY, faded out by the
    /// worldMapVisited shader where the texture says they are known or visited
    pub fn render(
        &mut self,
        vbo: &mut VBORenderer,
        [render_x, render_y]: [f32; 2],
        [min_x, min_y, max_x, max_y]: [i32; 4],
        world_scale: f32,
        blur: bool,
    ) {
        if self.main_menu {
            return;
        }
        let texture = self.update_texture();
        let RunTexture::Pixels { width, height, .. } = texture else {
            return;
        };
        let filter = if blur { 9729 } else { 9728 };
        let u = |cell: i32| (1 + (cell - self.min_x) * 8) as f32 / width as f32;
        let v = |cell: i32| (1 + (cell - self.min_y) * 8) as f32 / height as f32;
        let x = |cell: i32| render_x + ((cell - self.min_x) * 256) as f32 * world_scale;
        let y = |cell: i32| render_y + ((cell - self.min_y) * 256) as f32 * world_scale;
        let (max_x, max_y) = (max_x + 1, max_y + 1);
        vbo.start_run();
        vbo.set_shader(RunShader::WorldMapVisited);
        vbo.set_mode(Mode::Quads);
        vbo.set_texture_id(texture);
        vbo.set_min_mag_filters(filter, filter);
        vbo.set_clamp_st(33071, 33071);
        vbo.add_quad(
            [
                [x(min_x), y(min_y)],
                [x(max_x), y(min_y)],
                [x(max_x), y(max_y)],
                [x(min_x), y(max_y)],
            ],
            [
                [u(min_x), v(min_y)],
                [u(max_x), v(min_y)],
                [u(max_x), v(max_y)],
                [u(min_x), v(max_y)],
            ],
            self.color,
        );
        vbo.end_run();
    }

    /// zombie.worldMap.WorldMapVisited.renderGrid: thin lines between the units, further apart the further the view,
    /// everywhere outside the grid's cells and by the worldMapGrid shader only over unknown ones inside
    pub fn render_grid(
        &mut self,
        vbo: &mut VBORenderer,
        origin: [f32; 2],
        [min_x, min_y, max_x, max_y]: [i32; 4],
        world_scale: f32,
        zoom_f: f32,
    ) {
        if zoom_f < 11.0 {
            return;
        }
        let mult = match zoom_f {
            z if z < 13.0 => 8,
            z if z < 14.0 => 4,
            z if z < 15.0 => 2,
            _ => 1,
        };
        let [render_x, render_y] = origin;
        let (x1, y1) = (self.min_x * 8, self.min_y * 8);
        let (x2, y2) = ((self.max_x + 1) * 8, (self.max_y + 1) * 8);
        let (left, top) = (min_x * 8, min_y * 8);
        let (right, bottom) = ((max_x + 1) * 8, (max_y + 1) * 8);
        vbo.start_run();
        vbo.set_mode(Mode::Lines);
        vbo.set_line_width(0.5);
        for area in [
            [left, top, x1, bottom],
            [x1, top, x2 + mult, y1],
            [x1, y2, x2 + mult, bottom],
            [x2 + mult, top, right, bottom],
        ] {
            self.render_grid_lines_vertical(vbo, origin, area, world_scale, mult);
        }
        for area in [
            [left, top, right, y1],
            [left, y1, x1, y2 + mult],
            [x2, y1, right, y2 + mult],
            [left, y2 + mult, right, bottom],
        ] {
            self.render_grid_lines_horizontal(vbo, origin, area, world_scale, mult);
        }
        vbo.end_run();
        let texture = self.update_texture();
        let RunTexture::Pixels { width, height, .. } = texture else {
            return;
        };
        let (tw, th) = (width as f32, height as f32);
        let min_x = pz_math::clamp_i32(min_x, self.min_x, self.max_x);
        let min_y = pz_math::clamp_i32(min_y, self.min_y, self.max_y);
        let max_x = pz_math::clamp_i32(max_x, self.min_x, self.max_x);
        let max_y = pz_math::clamp_i32(max_y, self.min_y, self.max_y);
        let min_x_ui = render_x + (min_x * 256 - self.min_x * 256) as f32 * world_scale;
        let min_y_ui = render_y + (min_y * 256 - self.min_y * 256) as f32 * world_scale;
        let max_x_ui = min_x_ui + ((max_x - min_x + 1) * 256) as f32 * world_scale;
        let max_y_ui = min_y_ui + ((max_y - min_y + 1) * 256) as f32 * world_scale;
        let start = |vbo: &mut VBORenderer, uv_offset| {
            vbo.start_run();
            vbo.set_mode(Mode::Lines);
            vbo.set_line_width(0.5);
            vbo.set_texture_id(texture.clone());
            vbo.set_shader(RunShader::WorldMapGrid { uv_offset });
        };
        start(vbo, [0.5 / tw, 0.0]);
        for x in (min_x * 8..=(max_x + 1) * 8).step_by(mult as usize) {
            let ui = render_x + (x * 32 - self.min_x * 256) as f32 * world_scale;
            let u = (1 + x - self.min_x * 8) as f32 / tw;
            let v = (1 + self.height_in_cells() * 8) as f32 / th;
            vbo.add_element_uv(ui, min_y_ui, u, 1.0 / th, self.grid_color);
            vbo.add_element_uv(ui, max_y_ui, u, v, self.grid_color);
        }
        vbo.end_run();
        start(vbo, [0.0, 0.5 / th]);
        for y in (min_y * 8..=(max_y + 1) * 8).step_by(mult as usize) {
            let ui = render_y + (y * 32 - self.min_y * 256) as f32 * world_scale;
            let v = (1 + y - self.min_y * 8) as f32 / th;
            let u = (1 + self.width_in_cells() * 8) as f32 / tw;
            vbo.add_element_uv(min_x_ui, ui, 1.0 / tw, v, self.grid_color);
            vbo.add_element_uv(max_x_ui, ui, u, v, self.grid_color);
        }
        vbo.end_run();
    }

    /// zombie.worldMap.WorldMapVisited.renderGridLinesHorizontal
    fn render_grid_lines_horizontal(
        &self,
        vbo: &mut VBORenderer,
        [render_x, render_y]: [f32; 2],
        [min_x, min_y, max_x, max_y]: [i32; 4],
        world_scale: f32,
        mult: i32,
    ) {
        for y in (min_y..max_y).step_by(mult as usize) {
            let ui = render_y + (y * 32 - self.min_y * 256) as f32 * world_scale;
            vbo.add_element(
                render_x + (min_x * 32) as f32 * world_scale,
                ui,
                self.grid_color,
            );
            vbo.add_element(
                render_x + (max_x * 32) as f32 * world_scale,
                ui,
                self.grid_color,
            );
        }
    }

    /// zombie.worldMap.WorldMapVisited.renderGridLinesVertical
    fn render_grid_lines_vertical(
        &self,
        vbo: &mut VBORenderer,
        [render_x, render_y]: [f32; 2],
        [min_x, min_y, max_x, max_y]: [i32; 4],
        world_scale: f32,
        mult: i32,
    ) {
        for x in (min_x..max_x).step_by(mult as usize) {
            let ui = render_x + (x * 32 - self.min_x * 256) as f32 * world_scale;
            vbo.add_element(
                ui,
                render_y + (min_y * 32) as f32 * world_scale,
                self.grid_color,
            );
            vbo.add_element(
                ui,
                render_y + (max_y * 32) as f32 * world_scale,
                self.grid_color,
            );
        }
    }

    /// `saveHeader` and the array: the bytes `save()` writes.
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES + self.visited.len());
        for v in [253, 2, self.min_x, self.min_y, self.max_x, self.max_y, 8] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&self.visited);
        out
    }

    /// `load()` over the bytes of `map_visited.bin` (`None` is a missing file, which the original ignores). The
    /// shared slice buffer is taken as zero-filled when the load starts (see `ByteBuffer::wrap_slice_buffer`); the
    /// legacy row format reads each row into that same buffer, so a row cut short keeps the previous row's bytes
    /// after the new ones. An `Err` is the exception `getInstance` logs; what was set before it stays.
    pub fn load(&mut self, file: Option<&[u8]>) -> Result<(), String> {
        let Some(file) = file else {
            return Ok(());
        };
        let mut buf = vec![0u8; 28];
        let mut bis = Stream { data: file, pos: 0 };
        bis.read(&mut buf, 0, 24);
        let world_version = be_int(&buf, 0);
        let mut at = 4;
        let mut version = 1;
        if world_version >= 234 {
            version = be_int(&buf, at);
            at += 4;
            if !(1..=2).contains(&version) {
                return Err(format!(
                    "java.io.IOException: unknown file version {version}"
                ));
            }
            bis.read(&mut buf, 24, 4);
        }
        let min_x = be_int(&buf, at);
        let min_y = be_int(&buf, at + 4);
        let max_x = be_int(&buf, at + 8);
        let max_y = be_int(&buf, at + 12);
        let upc = be_int(&buf, at + 16);
        if version < 2
            || min_x != self.min_x
            || min_y != self.min_y
            || max_x != self.max_x
            || max_y != self.max_y
            || upc != 8
        {
            let row_len = max_x.wrapping_sub(min_x).wrapping_add(1).wrapping_mul(upc);
            if row_len < 0 {
                return Err(format!("java.lang.NegativeArraySizeException: {row_len}"));
            }
            let row_len = row_len as usize;
            if upc == 0 {
                return Err("java.lang.ArithmeticException: / by zero".to_string());
            }
            let spu = 256 / upc;
            // the row buffer is the slice buffer: row_len bytes are copied out of its start every row
            let mut sbuf = vec![0u8; row_len.max(buf.len())];
            sbuf[..buf.len()].copy_from_slice(&buf);
            if row_len > SLICE_BUFFER_CAPACITY {
                return Err("java.nio.BufferUnderflowException".to_string());
            }
            let mut y = min_y.wrapping_mul(upc);
            let y_end = max_y.wrapping_mul(upc);
            while y <= y_end {
                let num_bytes = bis.read(&mut sbuf, 0, row_len);
                let row = sbuf[..row_len].to_vec();
                if num_bytes < 0 {
                    return Err(format!(
                        "java.lang.IllegalArgumentException: newLimit < 0: ({num_bytes} < 0)"
                    ));
                }
                let mut x = min_x.wrapping_mul(upc);
                let x_end = max_x.wrapping_mul(upc);
                while x <= x_end {
                    let xx = x.wrapping_sub(min_x.wrapping_mul(upc));
                    let flags = i32::from(row[xx as usize] as i8);
                    self.set_flags(
                        x.wrapping_mul(spu),
                        y.wrapping_mul(spu),
                        x.wrapping_mul(spu).wrapping_add(spu).wrapping_sub(1),
                        y.wrapping_mul(spu).wrapping_add(spu).wrapping_sub(1),
                        flags,
                    );
                    x = x.wrapping_add(1);
                    if x == i32::MIN {
                        break;
                    }
                }
                y = y.wrapping_add(1);
                if y == i32::MIN {
                    break;
                }
            }
            return Ok(());
        }
        // the current format: the array is read in slice-buffer sized pieces
        let mut i = 0usize;
        while i < self.visited.len() {
            let size_read = bis.read_into_vec(SLICE_BUFFER_CAPACITY);
            match size_read {
                None => return Err(
                    "java.lang.ArrayIndexOutOfBoundsException: arraycopy: length -1 is negative"
                        .to_string(),
                ),
                Some(chunk) => {
                    if i + chunk.len() > self.visited.len() {
                        return Err(format!(
                            "java.lang.ArrayIndexOutOfBoundsException: arraycopy: last destination index {} out of bounds for byte[{}]",
                            i + chunk.len(),
                            self.visited.len()
                        ));
                    }
                    self.visited[i..i + chunk.len()].copy_from_slice(chunk);
                }
            }
            i += SLICE_BUFFER_CAPACITY;
        }
        Ok(())
    }
}

impl<'a> Stream<'a> {
    /// `read(in.array(), 0, capacity)` followed by the copy out of the buffer: the bytes read (at most `len`), or
    /// `None` at the end of the file.
    fn read_into_vec(&mut self, len: usize) -> Option<&'a [u8]> {
        if self.pos >= self.data.len() {
            return None;
        }
        let n = len.min(self.data.len() - self.pos);
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    #[test]
    fn a_walked_cell_is_visible_and_changes_the_texture() {
        let grid = GridBounds {
            min_x: 10,
            min_y: 20,
            max_x: 13,
            max_y: 23,
        };
        let mut v = WorldMapVisited::new(grid);
        let serial = |v: &mut WorldMapVisited| match v.update_texture() {
            RunTexture::Pixels { serial, rgba, .. } => (serial, rgba),
            RunTexture::Path(_) => unreachable!(),
        };
        let before = serial(&mut v);
        assert_eq!(before.0, serial(&mut v).0);
        assert!(!v.is_cell_visible(11, 21));
        v.update_player(0, 11.0 * 256.0 + 100.0, 21.0 * 256.0 + 100.0);
        assert!(v.is_cell_visible(11, 21));
        assert!(!v.is_cell_visible(13, 23));
        let (x, y) = (11 * 256 + 100, 21 * 256 + 100);
        assert!(v.is_visited(x, y, x, y) && v.is_known(x, y, x, y));
        let after = serial(&mut v);
        assert_ne!(before.0, after.0);
        // the unit (11, 11) of the grid, inside the border of one, in a texture 64 wide
        let at = (12 + 12 * 64) * 4;
        assert_eq!(before.1[at..at + 4], [255, 255, 255, 255]);
        assert_eq!(after.1[at..at + 4], [0, 0, 255, 255]);
    }

    // WorldMapVisited.Reset (decompiled/zombie/worldMap/WorldMapVisited.java): instance != null -> destroy, instance = null
    #[test]
    fn reset_drops_the_instance() {
        let grid = GridBounds {
            min_x: 0,
            min_y: 0,
            max_x: 1,
            max_y: 1,
        };
        let mut inst = Some(WorldMapVisited::new(grid));
        WorldMapVisited::reset(&mut inst);
        assert!(inst.is_none());
        WorldMapVisited::reset(&mut inst);
        assert!(inst.is_none());
    }
}
