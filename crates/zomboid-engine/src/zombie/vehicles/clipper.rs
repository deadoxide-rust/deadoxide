//! zombie.vehicles.Clipper: the game's JNI wrapper (`libPZClipper`, class `JNIClipper`) over a Clipper2 `Clipper64`
//! and mapbox earcut, ported from the arm64 build shipped with 42.21.0 for the calls that have callers here.
//!
//! What the native side does (read from the disassembly):
//! - `newInstance`: a default `Clipper64` (`PreserveCollinear` true, `ReverseSolution` false), an empty `PolyTree64`,
//!   an empty list of open result paths and an empty list of `JNIPolygon` (an outer ring and its holes);
//! - `clear`: `ClipperBase::Clear` (the added paths only);
//! - `addPath(n, buffer, bClip, bClosed)`: `n` float pairs read from the buffer, each `floor(v * 1000 + 0.5)` (separate f32
//!   roundings on x86-64) as an int64 point; a clip path when `bClip`, otherwise a subject, open unless `bClosed`;
//! - `generatePolygons(clipType, delta, joinType)`: the polygon list and the tree are emptied, then
//!   `ExecuteInternal(clipType, Positive, polytree)` and `BuildTree64`; on success `getPolygons`: every top-level node
//!   becomes a polygon (its ring, its children as holes, the islands inside those holes as further polygons, depth
//!   first, right after their parent), then every open result path a polygon of its own. Returns their count, or -1
//!   when the clipper failed. With `delta != 0` the tree is first grown by a `ClipperOffset` (miter limit 2, default
//!   arc tolerance, `delta * 1000`, end type polygon) over each of its paths, depth first, one group each (so holes grow
//!   with a positive delta, as outers do); the open result paths are offset too (butt ends). Nothing is kept between calls:
//!   each call clips the added paths again, so the deltas do not accumulate;
//! - `getPolygon(i, buffer)`: the outer ring as `short count` and float pairs;
//! - `triangulate2(i, buffer)`: `short count`, the points of the outer ring and the holes, then the earcut indices as
//!   shorts; returns the number of indices;
//! - `triangulate(i, buffer)`: earcut of polygon `i` (outer ring, then holes, indices into their points in that
//!   order), each corner written as `(float) v / 1000f`; returns the number of corners. The buffer's limit is checked
//!   before every float (`BufferOverflowException`).
use crate::native::clipper2::core::{Path64, Point64};
use crate::native::clipper2::engine::{ClipType, Clipper64, FillRule, PolyTree64};
use crate::native::clipper2::offset::{ClipperOffset, EndType, JoinType};
use crate::native::earcut::earcut;

/// JNIPolygon: an outer ring and its holes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JniPolygon {
    pub outer: Path64,
    pub holes: Vec<Path64>,
}

/// zombie.vehicles.Clipper (one native `JNIClipper`).
#[derive(Debug, Default)]
pub struct Clipper {
    clipper: Clipper64,
    polygons: Vec<JniPolygon>,
}

/// A Java exception the native side raised (`NewJavaException`), by class name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JavaException(pub &'static str);

impl Clipper {
    /// zombie.vehicles.Clipper.<init> (`newInstance`)
    pub fn new() -> Self {
        Self::default()
    }

    /// zombie.vehicles.Clipper.clear
    pub fn clear(&mut self) {
        self.clipper.clear();
    }

    /// zombie.vehicles.Clipper.addPath(int, ByteBuffer, boolean, boolean): the points are the float pairs the Java side
    /// put in the buffer.
    pub fn add_path(&mut self, points: &[(f32, f32)], b_clip: bool, b_closed: bool) {
        let path: Path64 = points
            .iter()
            .map(|&(x, y)| {
                Point64::new(
                    i64::from((x * 1000.0 + 0.5).floor() as i32),
                    i64::from((y * 1000.0 + 0.5).floor() as i32),
                )
            })
            .collect();
        if b_clip {
            self.clipper.add_clip(&[path]);
        } else if b_closed {
            self.clipper.add_subject(&[path]);
        } else {
            self.clipper.add_open_subject(&[path]);
        }
    }

    /// zombie.vehicles.Clipper.clipAABB: the box as a clip path.
    pub fn clip_aabb(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.add_path(&[(x1, y1), (x2, y1), (x2, y2), (x1, y2)], true, true);
    }

    /// zombie.vehicles.Clipper.generatePolygons(int, double, int). `Err` for a clip or join type no caller passes.
    pub fn generate_polygons(
        &mut self,
        clip_type: i32,
        delta: f64,
        join_type: i32,
    ) -> Result<i32, String> {
        let ct = match clip_type {
            0 => ClipType::NoClip,
            1 => ClipType::Intersection,
            2 => ClipType::Union,
            3 => ClipType::Difference,
            4 => ClipType::Xor,
            other => {
                return Err(format!(
                    "not ported: Clipper.generatePolygons clip type {other}"
                ))
            }
        };
        let jt = match join_type {
            0 => JoinType::Square,
            1 => JoinType::Bevel,
            2 => JoinType::Round,
            3 => JoinType::Miter,
            other => {
                return Err(format!(
                    "not ported: Clipper.generatePolygons join type {other}"
                ))
            }
        };
        self.polygons.clear();
        let mut tree = PolyTree64::default();
        let mut open = Vec::new();
        if !self
            .clipper
            .execute_tree(ct, FillRule::Positive, &mut tree, &mut open)
        {
            return Ok(-1);
        }
        // JNIClipper::getPolygons(double, JoinType): the tree (offset first), then the open paths
        if delta != 0.0 {
            let mut paths = Vec::new();
            tree_to_paths(&tree, 0, &mut paths);
            let mut offset = ClipperOffset::default();
            // one group per path: a hole is "reversed" on its own, so a positive delta widens it too
            for path in paths {
                offset.add_paths(&[path], jt, EndType::Polygon);
            }
            // the open result paths are thickened as well (butt ends), and still listed afterwards as they are
            for path in &open {
                offset.add_paths(std::slice::from_ref(path), jt, EndType::Butt);
            }
            offset.execute_tree(delta * 1000.0, &mut tree);
        }
        for &top in tree.children(0) {
            let i = self.polygons.len();
            self.polygons.push(JniPolygon::default());
            self.collect(&tree, top, i);
        }
        for path in open {
            self.polygons.push(JniPolygon {
                outer: path,
                holes: Vec::new(),
            });
        }
        Ok(self.polygons.len() as i32)
    }

    /// JNIClipper::getPolygons(const PolyPath64&, JNIPolygon*)
    fn collect(&mut self, tree: &PolyTree64, node: usize, poly: usize) {
        self.polygons[poly].outer = tree.nodes[node].polygon.clone();
        for &hole in tree.children(node) {
            self.polygons[poly]
                .holes
                .push(tree.nodes[hole].polygon.clone());
            for &island in tree.children(hole) {
                let i = self.polygons.len();
                self.polygons.push(JniPolygon::default());
                self.collect(tree, island, i);
            }
        }
    }

    /// The polygons of the last `generate_polygons`.
    pub fn polygons(&self) -> &[JniPolygon] {
        &self.polygons
    }

    /// `std::vector::at` throws `std::out_of_range`, which nothing catches on the native side.
    fn polygon(&self, index: i32) -> Result<&JniPolygon, JavaException> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.polygons.get(i))
            .ok_or(JavaException("native std::out_of_range"))
    }

    /// zombie.vehicles.Clipper.getPolygon(int, ByteBuffer): the outer ring's x, y pairs (the Java side reads the short
    /// count before them).
    pub fn get_polygon(&self, index: i32, capacity: usize) -> Result<Vec<f32>, JavaException> {
        let outer = &self.polygon(index)?.outer;
        if capacity < 2 + outer.len() * 8 {
            return Err(JavaException("java/nio/BufferOverflowException"));
        }
        Ok(floats(outer.iter()))
    }

    /// zombie.vehicles.Clipper.triangulate2(int, ByteBuffer): the points (outer ring, then holes) and the triangles'
    /// indices into them. `capacity` is the buffer's size in bytes, written from position 0.
    pub fn triangulate2(
        &self,
        index: i32,
        capacity: usize,
    ) -> Result<(Vec<f32>, Vec<i16>), JavaException> {
        let rings = self.rings(index)?;
        let indices = earcut(&rings);
        let points = floats(rings.iter().flatten());
        if capacity < 2 + points.len() * 4 + indices.len() * 2 {
            return Err(JavaException("java/nio/BufferOverflowException"));
        }
        Ok((points, indices.iter().map(|&i| i as i16).collect()))
    }

    fn rings(&self, index: i32) -> Result<Vec<Path64>, JavaException> {
        let poly = self.polygon(index)?;
        let mut rings: Vec<Path64> = Vec::with_capacity(1 + poly.holes.len());
        rings.push(poly.outer.clone());
        rings.extend(poly.holes.iter().cloned());
        Ok(rings)
    }

    /// zombie.vehicles.Clipper.triangulate(int, ByteBuffer): the triangle corners as x, y pairs, written into a buffer
    /// of `capacity` bytes from position 0. `Err` for the exceptions the native side raises.
    pub fn triangulate(&self, index: i32, capacity: usize) -> Result<Vec<f32>, JavaException> {
        let rings = self.rings(index)?;
        let points: Vec<Point64> = rings.iter().flatten().copied().collect();
        let indices = earcut(&rings);
        let mut out = Vec::with_capacity(indices.len() * 2);
        let mut pos = 0usize;
        for &i in &indices {
            let p = points[i as usize];
            for v in [p.x, p.y] {
                if capacity < pos + 4 {
                    return Err(JavaException("java/nio/BufferOverflowException"));
                }
                out.push(v as f32 / 1000.0);
                pos += 4;
            }
        }
        Ok(out)
    }
}

/// Clipper2Lib::PolyTreeToPaths64: every node's path, depth first.
fn tree_to_paths(tree: &PolyTree64, node: usize, out: &mut Vec<Path64>) {
    for &child in tree.children(node) {
        out.push(tree.nodes[child].polygon.clone());
        tree_to_paths(tree, child, out);
    }
}

/// Points as the floats the native side writes: `(float) v / 1000f`.
fn floats<'a>(points: impl Iterator<Item = &'a Point64>) -> Vec<f32> {
    points
        .flat_map(|p| [p.x as f32 / 1000.0, p.y as f32 / 1000.0])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit-square zone path (the Java side's floats): one polygon, two triangles whose corners are the square's.
    #[test]
    fn a_square_path_gives_one_polygon_of_two_triangles() {
        let mut c = Clipper::new();
        c.clear();
        c.add_path(
            &[(10.0, 20.0), (14.0, 20.0), (14.0, 23.0), (10.0, 23.0)],
            false,
            true,
        );
        assert_eq!(c.generate_polygons(3, 0.0, 0), Ok(1));
        let t = c.triangulate(0, 3072).expect("triangles");
        assert_eq!(t.len(), 12);
        let mut corners: Vec<(i32, i32)> =
            t.chunks(2).map(|p| (p[0] as i32, p[1] as i32)).collect();
        corners.sort_unstable();
        corners.dedup();
        assert_eq!(corners, vec![(10, 20), (10, 23), (14, 20), (14, 23)]);
        assert_eq!(
            c.triangulate(0, 40),
            Err(JavaException("java/nio/BufferOverflowException"))
        );
        assert_eq!(
            c.triangulate(1, 3072),
            Err(JavaException("native std::out_of_range"))
        );
    }

    /// The values the original prints (oracle `mapclipper`): a miter offset of 1 grows the square by 1 on each side.
    #[test]
    fn an_offset_square_grows_and_is_indexed() {
        let mut c = Clipper::new();
        c.add_path(
            &[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            false,
            true,
        );
        assert_eq!(c.generate_polygons(3, 1.0, 3), Ok(1));
        let (points, indices) = c.triangulate2(0, 3072).expect("triangles");
        assert_eq!(points, [11.0, 11.0, -1.0, 11.0, -1.0, -1.0, 11.0, -1.0]);
        assert_eq!(indices, [2, 3, 0, 0, 1, 2]);
    }
}
