//! zombie.worldMap.WorldMapData and what a map's `worldmap.xml` holds: WorldMapCell, WorldMapFeature,
//! WorldMapGeometry, WorldMapPoints; WorldMapBinary and WorldMapXML, which read it.
//! PLACEHOLDER: the asset manager's file task is a plain read when the data is first asked for (the original reads on
//! another thread and draws the map without the data until then).
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::rc::Rc;

use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::map_files::MapFiles;
use crate::zombie::util::pz_xml_util::{self, XmlElement};
use crate::zombie::vehicles::clipper::Clipper;

/// zombie.worldMap.WorldMapProperties (a HashMap; only looked up and compared)
pub type WorldMapProperties = BTreeMap<Rc<str>, Rc<str>>;

/// zombie.worldMap.WorldMapGeometry.Type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryType {
    LineString,
    Point,
    Polygon,
}

impl GeometryType {
    /// `Type.valueOf`
    fn value_of(name: &str) -> Result<Self, String> {
        match name {
            "LineString" => Ok(Self::LineString),
            "Point" => Ok(Self::Point),
            "Polygon" => Ok(Self::Polygon),
            _ => Err(format!("java.lang.IllegalArgumentException: No enum constant zombie.worldMap.WorldMapGeometry.Type.{name}")),
        }
    }
}

/// zombie.worldMap.WorldMapPoints: a run of x, y pairs in the cell's point buffer
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldMapPoints {
    pub first_point: i16,
    pub point_count: i16,
}

impl WorldMapPoints {
    /// zombie.worldMap.WorldMapPoints.numPoints
    pub fn num_points(&self) -> i32 {
        i32::from(self.point_count)
    }

    fn at(&self, buffer: &[i16], i: i32) -> i32 {
        let at = usize::try_from(i32::from(self.first_point) + i).ok();
        // out of the buffer the original throws an IndexOutOfBoundsException (a cell of more than 16383 points)
        at.and_then(|at| buffer.get(at))
            .map_or(0, |v| i32::from(*v))
    }

    /// zombie.worldMap.WorldMapPoints.getX
    pub fn get_x(&self, point_buffer: &[i16], index: i32) -> i32 {
        self.at(point_buffer, index * 2)
    }

    /// zombie.worldMap.WorldMapPoints.getY
    pub fn get_y(&self, point_buffer: &[i16], index: i32) -> i32 {
        self.at(point_buffer, index * 2 + 1)
    }

    /// zombie.worldMap.WorldMapPoints.calculateBounds
    pub fn bounds(&self, point_buffer: &[i16]) -> [i32; 4] {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for i in 0..self.num_points() {
            let (px, py) = (self.get_x(point_buffer, i), self.get_y(point_buffer, i));
            b = [b[0].min(px), b[1].min(py), b[2].max(px), b[3].max(py)];
        }
        b
    }

    /// zombie.worldMap.WorldMapPoints.isClockwise
    pub fn is_clockwise(&self, point_buffer: &[i16]) -> bool {
        let mut sum = 0.0f32;
        let n = self.num_points();
        for i in 0..n {
            let p1 = (self.get_x(point_buffer, i), self.get_y(point_buffer, i));
            let j = (i + 1) % n;
            let p2 = (self.get_x(point_buffer, j), self.get_y(point_buffer, j));
            sum += (p2.0 - p1.0).wrapping_mul(p2.1 + p1.1) as f32;
        }
        sum > 0.0
    }

    /// The points in the order the clipper gets them: counter-clockwise
    fn for_clipper(&self, point_buffer: &[i16]) -> Vec<(f32, f32)> {
        let n = self.num_points();
        let point = |i| {
            (
                self.get_x(point_buffer, i) as f32,
                self.get_y(point_buffer, i) as f32,
            )
        };
        if self.is_clockwise(point_buffer) {
            (0..n).rev().map(point).collect()
        } else {
            (0..n).map(point).collect()
        }
    }
}

/// zombie.worldMap.WorldMapGeometry.TrianglesPerZoom
#[derive(Clone, Debug, PartialEq)]
pub struct TrianglesPerZoom {
    pub first_index: i32,
    pub index_count: i16,
    pub delta: f64,
}

/// zombie.worldMap.WorldMapGeometry
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapGeometry {
    pub kind: GeometryType,
    pub points: Vec<WorldMapPoints>,
    /// minX, minY, maxX, maxY
    pub bounds: [i32; 4],
    /// Of the triangles in the cell's index buffer; -1 before `triangulate`
    pub first_index: i32,
    pub index_count: i16,
    pub triangles_per_zoom: Option<Vec<TrianglesPerZoom>>,
    pub failed_to_triangulate: bool,
}

impl WorldMapGeometry {
    fn new(kind: GeometryType) -> Self {
        WorldMapGeometry {
            kind,
            points: Vec::new(),
            bounds: [0; 4],
            first_index: -1,
            index_count: -1,
            triangles_per_zoom: None,
            failed_to_triangulate: false,
        }
    }

    /// zombie.worldMap.WorldMapGeometry.calculateBounds
    fn calculate_bounds(&mut self, point_buffer: &[i16]) {
        let mut b = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for p in &self.points {
            let p = p.bounds(point_buffer);
            b = [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[2]),
                b[3].max(p[3]),
            ];
        }
        self.bounds = b;
    }

    /// zombie.worldMap.WorldMapGeometry.containsPoint with isPointInPolygon_WindingNumber
    pub fn contains_point(&self, point_buffer: &[i16], x: f32, y: f32) -> bool {
        let Some(outer) = self.points.first() else {
            return false;
        };
        if self.kind != GeometryType::Polygon {
            return false;
        }
        // isLeft
        let is_left =
            |x0: f32, y0: f32, x1: f32, y1: f32| (x1 - x0) * (y - y0) - (x - x0) * (y1 - y0);
        let mut wn = 0;
        let n = outer.num_points();
        for i in 0..n {
            let j = (i + 1) % n;
            let x1 = outer.get_x(point_buffer, i) as f32;
            let y1 = outer.get_y(point_buffer, i) as f32;
            let x2 = outer.get_x(point_buffer, j) as f32;
            let y2 = outer.get_y(point_buffer, j) as f32;
            if y1 <= y {
                if y2 > y && is_left(x1, y1, x2, y2) > 0.0 {
                    wn += 1;
                }
            } else if y2 <= y && is_left(x1, y1, x2, y2) < 0.0 {
                wn -= 1;
            }
        }
        wn != 0
    }

    /// zombie.worldMap.WorldMapGeometry.findTriangles
    pub fn find_triangles(&self, delta: f64) -> Option<&TrianglesPerZoom> {
        let list = self.triangles_per_zoom.as_ref()?;
        list.iter().find(|t| t.delta == delta)
    }

    /// zombie.worldMap.WorldMapGeometry.clearTriangles
    fn clear_triangles(&mut self) {
        self.first_index = -1;
        self.index_count = -1;
        self.triangles_per_zoom = None;
    }
}

/// zombie.worldMap.WorldMapFeature
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapFeature {
    pub geometry: Option<WorldMapGeometry>,
    /// Its set in WorldMapData.properties: equal sets are one, as the readers' `sharedProperties` makes them
    pub properties: u32,
}

impl WorldMapFeature {
    fn has(&self, kind: GeometryType) -> bool {
        self.geometry.as_ref().is_some_and(|g| g.kind == kind)
    }

    /// zombie.worldMap.WorldMapFeature.hasLineString
    pub fn has_line_string(&self) -> bool {
        self.has(GeometryType::LineString)
    }

    /// zombie.worldMap.WorldMapFeature.hasPoint
    pub fn has_point(&self) -> bool {
        self.has(GeometryType::Point)
    }

    /// zombie.worldMap.WorldMapFeature.hasPolygon
    pub fn has_polygon(&self) -> bool {
        self.has(GeometryType::Polygon)
    }
}

/// zombie.worldMap.WorldMapCell
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapCell {
    pub x: i32,
    pub y: i32,
    pub features: Vec<WorldMapFeature>,
    pub priority: i32,
    /// `clipHigherPriorityCells`: x1, y1, x2, y2 of each 300-cell of a folder before this one
    clip_higher_priority_cells: Option<Vec<i32>>,
    pub point_buffer: Vec<i16>,
    pub index_buffer: Vec<i16>,
    pub triangle_buffer: Vec<f32>,
}

impl WorldMapCell {
    fn new(x: i32, y: i32) -> Self {
        WorldMapCell {
            x,
            y,
            features: Vec::new(),
            priority: -1,
            clip_higher_priority_cells: None,
            point_buffer: Vec::new(),
            index_buffer: Vec::new(),
            triangle_buffer: Vec::new(),
        }
    }

    /// zombie.worldMap.WorldMapCell.hitTest: the indices of the features under a world point
    pub fn hit_test(&self, x: f32, y: f32, features: &mut Vec<usize>) {
        let (x, y) = (x - (self.x * 256) as f32, y - (self.y * 256) as f32);
        for (i, f) in self.features.iter().enumerate() {
            let hit = f.geometry.as_ref();
            if hit.is_some_and(|g| g.contains_point(&self.point_buffer, x, y)) {
                features.push(i);
            }
        }
    }

    /// zombie.worldMap.WorldMapCell.clearTriangles
    pub fn clear_triangles(&mut self) {
        self.priority = -1;
        self.clip_higher_priority_cells = None;
        for g in self.features.iter_mut().filter_map(|f| f.geometry.as_mut()) {
            g.clear_triangles();
        }
        self.index_buffer = Vec::new();
        self.triangle_buffer = Vec::new();
    }

    /// The corners of the triangles of an index range, three for each. An index out of the buffers, where the
    /// original throws and leaves the rest of the map undrawn, ends them.
    pub fn triangle_points(&self, first: i32, count: i16) -> impl Iterator<Item = [f32; 2]> + '_ {
        let first = usize::try_from(first).unwrap_or(usize::MAX);
        // `for (j = 0; j < indexCount; j += 3)`: a count short of a whole triangle still draws it
        let end = first.saturating_add((count.max(0) as usize).div_ceil(3) * 3);
        let indices = self.index_buffer.get(first..end).unwrap_or_default();
        indices.iter().map_while(|&i| {
            let i = usize::from(i as u16) * 2;
            Some([
                *self.triangle_buffer.get(i)?,
                *self.triangle_buffer.get(i + 1)?,
            ])
        })
    }

    /// The part of WorldMapGeometry.triangulate that fills the cell's `clipHigherPriorityCells`
    fn calc_clip_higher_priority_cells(&mut self, map_files: &[MapFiles]) {
        if self.clip_higher_priority_cells.is_some() {
            return;
        }
        let cell300 = |cell: i32| (cell as f32 * 256.0f32 / 300.0f32).floor() as i32;
        let (min_x, max_x) = (cell300(self.x), cell300(self.x + 1));
        let (min_y, max_y) = (cell300(self.y), cell300(self.y + 1));
        let mut clip = Vec::new();
        for files in map_files.iter().take(self.priority.max(0) as usize) {
            for cy in min_y..=max_y {
                for cx in min_x..=max_x {
                    if files.has_cell300(cx, cy) {
                        let (x1, y1) = (cx * 300 - self.x * 256, cy * 300 - self.y * 256);
                        clip.extend([x1, y1, x1 + 300, y1 + 300]);
                    }
                }
            }
        }
        self.clip_higher_priority_cells = Some(clip);
    }

    /// The polygons of the clipper's last run as triangles at the end of the cell's buffers: the first index (-1
    /// without any) and the index count added to `count`.
    fn append_triangles(&mut self, clipper: &Clipper, num_polys: i32, count: i16) -> (i32, i16) {
        let (mut first_index, mut index_count) = (-1, count);
        for i in 0..num_polys {
            // the buffer has room for 50 times the outer ring's points: past it the original throws
            let Ok((points, indices)) = clipper.triangulate2(i, usize::MAX) else {
                continue;
            };
            if indices.len() < 3 {
                continue;
            }
            let first_point = (self.triangle_buffer.len() / 2) as i32;
            self.triangle_buffer.extend(points);
            if first_index == -1 {
                first_index = self.index_buffer.len() as i32;
            }
            index_count = index_count.wrapping_add(indices.len() as i16);
            self.index_buffer.extend(
                indices
                    .iter()
                    .map(|&index| (first_point + i32::from(index)) as i16),
            );
        }
        (first_index, index_count)
    }

    /// zombie.worldMap.WorldMapGeometry.triangulate of the feature `index`: its polygon less its holes, what lies
    /// outside the cell and the cells of higher priority folders; then again grown by each `delta`.
    pub fn triangulate(&mut self, index: usize, delta: Option<&[f64]>, map_files: &[MapFiles]) {
        const DIFFERENCE: i32 = 3;
        let Some(mut g) = self.features[index].geometry.take() else {
            return;
        };
        let mut clipper = Clipper::new();
        for (i, p) in g.points.iter().enumerate() {
            clipper.add_path(&p.for_clipper(&self.point_buffer), i > 0, true);
        }
        if g.bounds[0] < 0 || g.bounds[1] < 0 || g.bounds[2] > 256 || g.bounds[3] > 256 {
            let outside = [
                (-768.0, -768.0),
                (1024.0, -768.0),
                (1024.0, 1024.0),
                (-768.0, 1024.0),
                (-768.0, 0.0),
                (0.0, 0.0),
                (0.0, 256.0),
                (256.0, 256.0),
                (256.0, 0.0),
                (-768.0, 0.0),
            ];
            clipper.add_path(&outside, true, true);
        }
        self.calc_clip_higher_priority_cells(map_files);
        for c in self
            .clip_higher_priority_cells
            .as_deref()
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
        {
            clipper.clip_aabb(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32);
        }
        g.first_index = 0;
        g.index_count = 0;
        let num_polys = clipper.generate_polygons(DIFFERENCE, 0.0, 0).unwrap_or(-1);
        if num_polys > 0 {
            let (first, count) = self.append_triangles(&clipper, num_polys, 0);
            // `(short) indexBuffer.position()`
            g.first_index = i32::from(first as i16);
            g.index_count = count;
            for (i, d) in delta.unwrap_or_default().iter().enumerate() {
                let delta2 = d - if i == 0 {
                    0.0
                } else {
                    delta.unwrap_or_default()[i - 1]
                };
                let num_polys = clipper
                    .generate_polygons(DIFFERENCE, delta2, 0)
                    .unwrap_or(-1);
                if num_polys > 0 {
                    // TrianglesPerZoom.indexCount starts at -1
                    let (first_index, index_count) = self.append_triangles(&clipper, num_polys, -1);
                    if index_count >= 3 {
                        g.triangles_per_zoom
                            .get_or_insert_default()
                            .push(TrianglesPerZoom {
                                first_index,
                                index_count,
                                delta: *d,
                            });
                    }
                }
            }
        }
        self.features[index].geometry = Some(g);
    }
}

/// zombie.worldMap.WorldMapData: the cells of one file
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldMapData {
    pub relative_file_name: String,
    pub cells: Vec<WorldMapCell>,
    pub properties: Vec<WorldMapProperties>,
    cell_lookup: HashMap<(i32, i32), usize>,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

impl WorldMapData {
    /// zombie.worldMap.WorldMapDataAssetManager.startLoading: the `.bin` beside the file, else the XML; `Err` leaves
    /// the asset failed
    pub fn read(path: &Path) -> Result<WorldMapData, String> {
        let mut bin = path.as_os_str().to_owned();
        bin.push(".bin");
        let bin = Path::new(&bin);
        let mut data = WorldMapData::default();
        if crate::vfs::exists(bin) {
            let bytes = std::fs::read(bin).map_err(|e| format!("{}: {e}", bin.display()))?;
            read_binary(&bytes, &mut data)?;
        } else {
            let root = pz_xml_util::parse_xml(path)?;
            if root.name != "world" {
                return Err("not a world".to_owned());
            }
            parse_world(&root, &mut data);
        }
        data.on_loaded();
        Ok(data)
    }

    /// zombie.worldMap.WorldMapData.onLoaded
    fn on_loaded(&mut self) {
        (self.min_x, self.min_y) = (i32::MAX, i32::MAX);
        (self.max_x, self.max_y) = (i32::MIN, i32::MIN);
        self.cell_lookup.clear();
        for (i, cell) in self.cells.iter().enumerate() {
            self.cell_lookup.insert((cell.x, cell.y), i);
            self.min_x = self.min_x.min(cell.x);
            self.min_y = self.min_y.min(cell.y);
            self.max_x = self.max_x.max(cell.x);
            self.max_y = self.max_y.max(cell.y);
        }
    }

    /// zombie.worldMap.WorldMapData.getCell: its index in `cells`
    pub fn get_cell(&self, x: i32, y: i32) -> Option<usize> {
        self.cell_lookup.get(&(x, y)).copied()
    }

    /// zombie.worldMap.WorldMapData.hitTest: the cell and the features under a world point
    pub fn hit_test(&self, x: f32, y: f32) -> Vec<(usize, usize)> {
        let (cx, cy) = (
            pz_math::floor(x / 256.0) as i32,
            pz_math::floor(y / 256.0) as i32,
        );
        if cx < self.min_x || cx > self.max_x || cy < self.min_y || cy > self.max_y {
            return Vec::new();
        }
        let Some(cell) = self.get_cell(cx, cy) else {
            return Vec::new();
        };
        let mut features = Vec::new();
        self.cells[cell].hit_test(x, y, &mut features);
        features.into_iter().map(|f| (cell, f)).collect()
    }

    /// zombie.worldMap.WorldMapData.clearTriangles
    pub fn clear_triangles(&mut self) {
        for cell in &mut self.cells {
            cell.clear_triangles();
        }
    }
}

/// zombie.worldMap.WorldMapData.s_fileNameToData: every file read, by its absolute name; `None` where reading failed
#[derive(Debug, Default)]
pub struct WorldMapDataCache {
    data: HashMap<String, Option<WorldMapData>>,
}

impl WorldMapDataCache {
    /// zombie.worldMap.WorldMapData.getOrCreateData, the file read at once
    pub fn get_or_create(&mut self, abs: &str, path: &Path) -> Option<&mut WorldMapData> {
        let read = || match WorldMapData::read(path) {
            Ok(data) => Some(data),
            Err(e) => {
                eprintln!("Failed to load asset: {abs}: {e}");
                None
            }
        };
        self.data
            .entry(abs.to_owned())
            .or_insert_with(read)
            .as_mut()
    }

    /// The data of a file already read (`isReady`)
    pub fn get_mut(&mut self, abs: &str) -> Option<&mut WorldMapData> {
        self.data.get_mut(abs).and_then(Option::as_mut)
    }

    /// See `get_mut`
    pub fn get(&self, abs: &str) -> Option<&WorldMapData> {
        self.data.get(abs).and_then(Option::as_ref)
    }

    /// zombie.worldMap.WorldMapData.Reset
    pub fn reset(&mut self) {
        for data in self.data.values_mut().flatten() {
            data.clear_triangles();
        }
    }
}

/// The readers' `sharedStrings` and `sharedProperties`
#[derive(Default)]
struct Shared {
    strings: HashMap<String, Rc<str>>,
    properties: HashMap<WorldMapProperties, u32>,
    list: Vec<WorldMapProperties>,
}

impl Shared {
    fn string(&mut self, s: &str) -> Rc<str> {
        if let Some(s) = self.strings.get(s) {
            return s.clone();
        }
        let shared: Rc<str> = Rc::from(s);
        self.strings.insert(s.to_owned(), shared.clone());
        shared
    }

    /// getOrCreateProperties of zombie.worldMap.WorldMapBinary and zombie.worldMap.WorldMapXML
    fn properties(&mut self, p: WorldMapProperties) -> u32 {
        if let Some(p) = self.properties.get(&p) {
            return *p;
        }
        let index = self.list.len() as u32;
        self.list.push(p.clone());
        self.properties.insert(p, index);
        index
    }
}

/// zombie.worldMap.WorldMapBinary's little-endian reads
struct Reader<'a> {
    bytes: &'a [u8],
    strings: Vec<Rc<str>>,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (head, rest) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or("java.io.EOFException")?;
        self.bytes = rest;
        Ok(*head)
    }

    fn read_int(&mut self) -> Result<i32, String> {
        self.take().map(i32::from_le_bytes)
    }

    fn read_short(&mut self) -> Result<i16, String> {
        self.take().map(i16::from_le_bytes)
    }

    /// `in.read()`: -1 at the end, which the loops over it take as none
    fn read_byte(&mut self) -> i32 {
        self.take::<1>().map_or(-1, |b| i32::from(b[0]))
    }

    /// zombie.worldMap.WorldMapBinary.readStringTable
    fn read_string_table(&mut self, shared: &mut Shared) -> Result<(), String> {
        for _ in 0..self.read_int()? {
            let length = self.read_short()?;
            let length = usize::try_from(length).map_err(|_| "negative string length")?;
            let (s, rest) = self
                .bytes
                .split_at_checked(length)
                .ok_or("java.io.EOFException")?;
            self.bytes = rest;
            self.strings
                .push(shared.string(&String::from_utf8_lossy(s)));
        }
        Ok(())
    }

    /// zombie.worldMap.WorldMapBinary.readStringIndexed
    fn read_string_indexed(&mut self) -> Result<Rc<str>, String> {
        let index = self.read_short()?;
        usize::try_from(index)
            .ok()
            .and_then(|i| self.strings.get(i).cloned())
            .ok_or_else(|| format!("invalid string-table index {index}"))
    }

    /// zombie.worldMap.WorldMapBinary.parseCell
    fn parse_cell(&mut self, shared: &mut Shared) -> Result<Option<WorldMapCell>, String> {
        let x = self.read_int()?;
        if x == -1 {
            return Ok(None);
        }
        let mut cell = WorldMapCell::new(x, self.read_int()?);
        for _ in 0..self.read_int()? {
            let geometry = self.parse_geometry(&mut cell)?;
            let mut properties = WorldMapProperties::new();
            for _ in 0..self.read_byte() {
                let name = self.read_string_indexed()?;
                properties.insert(name, self.read_string_indexed()?);
            }
            cell.features.push(WorldMapFeature {
                geometry: Some(geometry),
                properties: shared.properties(properties),
            });
        }
        cell.features.shrink_to_fit();
        cell.point_buffer.shrink_to_fit();
        Ok(Some(cell))
    }

    /// zombie.worldMap.WorldMapBinary.parseGeometry with parseGeometryCoordinates
    fn parse_geometry(&mut self, cell: &mut WorldMapCell) -> Result<WorldMapGeometry, String> {
        let mut geometry =
            WorldMapGeometry::new(GeometryType::value_of(&self.read_string_indexed()?)?);
        for _ in 0..self.read_byte() {
            let num_points = self.read_short()?;
            let first_point = cell.point_buffer.len() as i16;
            for _ in 0..num_points {
                let x = self.read_short()?;
                let y = self.read_short()?;
                cell.point_buffer.extend([x, y]);
            }
            geometry.points.push(WorldMapPoints {
                first_point,
                point_count: num_points,
            });
        }
        geometry.points.shrink_to_fit();
        geometry.calculate_bounds(&cell.point_buffer);
        Ok(geometry)
    }
}

/// zombie.worldMap.WorldMapBinary.read
fn read_binary(bytes: &[u8], data: &mut WorldMapData) -> Result<(), String> {
    let mut r = Reader {
        bytes,
        strings: Vec::new(),
    };
    if r.take::<4>().ok() != Some(*b"IGMB") {
        return Err("invalid format (magic doesn't match)".to_owned());
    }
    match r.read_int()? {
        2 => {}
        1 => return Err("version 1 (cell size 300) is not supported".to_owned()),
        version => return Err(format!("unrecognized version {version}")),
    }
    let cell_size = r.read_int()?;
    let (width, height) = (r.read_int()?, r.read_int()?);
    if cell_size != 256 {
        return Err(format!("unsupported cell size {cell_size}"));
    }
    let mut shared = Shared::default();
    r.read_string_table(&mut shared)?;
    for _ in 0..height {
        for _ in 0..width {
            data.cells.extend(r.parse_cell(&mut shared)?);
        }
    }
    data.properties = shared.list;
    Ok(())
}

/// zombie.worldMap.WorldMapXML.parseWorld
fn parse_world(node: &XmlElement, data: &mut WorldMapData) {
    let mut shared = Shared::default();
    for child in node.elements() {
        if child.name == "cell" {
            data.cells.push(parse_cell(child, &mut shared));
        } else {
            eprintln!("Warning: Unrecognised element '{}", child.name);
        }
    }
    data.properties = shared.list;
}

/// zombie.worldMap.WorldMapXML.parseCell
fn parse_cell(node: &XmlElement, shared: &mut Shared) -> WorldMapCell {
    let int = |name| pz_math::try_parse_int(Some(node.attribute(name)), 0);
    let mut cell = WorldMapCell::new(int("x"), int("y"));
    for child in node.elements() {
        if java::equals_ignore_case("feature", &child.name) {
            let feature = parse_feature(child, &mut cell, shared);
            cell.features.push(feature);
        }
    }
    cell
}

/// zombie.worldMap.WorldMapXML.parseFeature with parseFeatureProperties. A feature without properties has none here;
/// the original leaves them null and the map's first filter throws.
fn parse_feature(
    node: &XmlElement,
    cell: &mut WorldMapCell,
    shared: &mut Shared,
) -> WorldMapFeature {
    let mut feature = WorldMapFeature {
        geometry: None,
        properties: shared.properties(WorldMapProperties::new()),
    };
    for child in node.elements() {
        if java::equals_ignore_case("geometry", &child.name) {
            match parse_geometry(child, cell) {
                Ok(_) if feature.geometry.is_some() => {
                    eprintln!("Error while parsing xml element: {}: only one feature geometry is supported", child.name);
                }
                Ok(g) => feature.geometry = Some(g),
                Err(e) => eprintln!("Error while parsing xml element: {}: {e}", child.name),
            }
        }
        if java::equals_ignore_case("properties", &child.name) {
            let mut properties = WorldMapProperties::new();
            for p in child.elements() {
                if java::equals_ignore_case("property", &p.name) {
                    let name = shared.string(p.attribute("name"));
                    properties.insert(name, shared.string(p.attribute("value")));
                }
            }
            feature.properties = shared.properties(properties);
        }
    }
    feature
}

/// zombie.worldMap.WorldMapXML.parseGeometry with parseGeometryCoordinates and parsePoint
fn parse_geometry(node: &XmlElement, cell: &mut WorldMapCell) -> Result<WorldMapGeometry, String> {
    let mut geometry = WorldMapGeometry::new(GeometryType::value_of(node.attribute("type"))?);
    for child in node.elements() {
        if !java::equals_ignore_case("coordinates", &child.name) {
            continue;
        }
        let first_point = cell.point_buffer.len();
        for p in child.elements() {
            if java::equals_ignore_case("point", &p.name) {
                let int = |name| pz_math::try_parse_int(Some(p.attribute(name)), 0);
                cell.point_buffer.extend([int("x") as i16, int("y") as i16]);
            }
        }
        // `(short) (lastPoint - firstPoint)` counts shorts, two for each point: the XML's points are read twice as
        // far as they go (the game ships the .bin, where the count is right)
        geometry.points.push(WorldMapPoints {
            first_point: first_point as i16,
            point_count: (cell.point_buffer.len() - first_point) as i16,
        });
    }
    geometry.calculate_bounds(&cell.point_buffer);
    Ok(geometry)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One cell (3, 4) with a 10 x 20 building at (5, 6), as the format is laid out
    fn binary() -> Vec<u8> {
        let mut b = b"IGMB".to_vec();
        for v in [2i32, 256, 1, 1, 3] {
            b.extend(v.to_le_bytes());
        }
        for s in ["Polygon", "building", "yes"] {
            b.extend((s.len() as i16).to_le_bytes());
            b.extend(s.as_bytes());
        }
        for v in [3i32, 4, 1] {
            b.extend(v.to_le_bytes());
        }
        b.extend(0i16.to_le_bytes());
        b.push(1);
        for v in [4i16, 5, 6, 15, 6, 15, 26, 5, 26] {
            b.extend(v.to_le_bytes());
        }
        b.push(1);
        for v in [1i16, 2] {
            b.extend(v.to_le_bytes());
        }
        b
    }

    #[test]
    fn a_binary_cell_is_read_found_and_hit() {
        let mut data = WorldMapData::default();
        read_binary(&binary(), &mut data).expect("data");
        data.on_loaded();
        assert_eq!(data.get_cell(3, 4), Some(0));
        let cell = &data.cells[0];
        let feature = &cell.features[0];
        assert!(feature.has_polygon());
        let properties = &data.properties[feature.properties as usize];
        assert_eq!(properties.get("building").map(|v| &**v), Some("yes"));
        let g = feature.geometry.as_ref().expect("geometry");
        assert_eq!(g.bounds, [5, 6, 15, 26]);
        assert_eq!(
            data.hit_test(3.0 * 256.0 + 7.0, 4.0 * 256.0 + 8.0),
            [(0, 0)]
        );
        assert!(data
            .hit_test(3.0 * 256.0 + 2.0, 4.0 * 256.0 + 8.0)
            .is_empty());
    }

    #[test]
    fn a_cut_off_file_is_an_error() {
        let b = binary();
        assert!(read_binary(&b[..b.len() - 9], &mut WorldMapData::default()).is_err());
        assert!(read_binary(b"XXXX", &mut WorldMapData::default()).is_err());
    }

    #[test]
    fn triangles_cover_the_polygon() {
        let mut data = WorldMapData::default();
        read_binary(&binary(), &mut data).expect("data");
        let cell = &mut data.cells[0];
        cell.triangulate(0, None, &[]);
        let g = cell.features[0].geometry.as_ref().expect("geometry");
        assert_eq!((g.first_index, g.index_count), (0, 6));
        let area: f32 = cell
            .index_buffer
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let p = |i: i16| {
                    let i = i as u16 as usize * 2;
                    (cell.triangle_buffer[i], cell.triangle_buffer[i + 1])
                };
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0
            })
            .sum();
        assert_eq!(area, 200.0);
    }
}
