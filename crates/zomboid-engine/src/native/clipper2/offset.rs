//! Clipper2Lib `clipper.offset.cpp` (Clipper2 1.5.4, Angus Johnson, Boost Software License 1.0; see `mod.rs`) with the
//! few `clipper.core.h` helpers only it uses. No delta callback, no USINGZ, no `ErrorCode` (the game reads none).
use std::f64::consts::PI;

use super::core::{Path64, Paths64, Point64, Rect64};
use super::engine::{ClipType, Clipper64, FillRule, PolyTree64};

const FLOATING_POINT_TOLERANCE: f64 = 1e-12;
const ARC_CONST: f64 = 0.002; // 1/500

/// Clipper2Lib::JoinType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinType {
    Square,
    Bevel,
    Round,
    Miter,
}

/// Clipper2Lib::EndType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndType {
    Polygon,
    Joined,
    Butt,
    Square,
    Round,
}

/// Clipper2Lib::PointD
#[derive(Clone, Copy, Debug, Default)]
struct PointD {
    x: f64,
    y: f64,
}

impl PointD {
    fn new(x: f64, y: f64) -> Self {
        PointD { x, y }
    }
    fn of(p: Point64) -> Self {
        PointD::new(p.x as f64, p.y as f64)
    }
}

/// The `Point64(double, double)` constructor.
fn pt64(x: f64, y: f64) -> Point64 {
    Point64::from_f64(x, y)
}

/// Clipper2Lib::Area (Path64); only its sign and zero matter here.
fn area(path: &[Point64]) -> f64 {
    let cnt = path.len();
    if cnt < 3 {
        return 0.0;
    }
    let mut a = 0.0;
    let mut it2 = cnt - 1;
    let mut it1 = 0;
    let stop = if cnt & 1 == 0 { cnt } else { cnt - 1 };
    while it1 != stop {
        a += (path[it2].y + path[it1].y) as f64 * (path[it2].x - path[it1].x) as f64;
        it2 = it1 + 1;
        a += (path[it1].y + path[it2].y) as f64 * (path[it1].x - path[it2].x) as f64;
        it1 += 2;
    }
    if cnt & 1 != 0 {
        a += (path[it2].y + path[it1].y) as f64 * (path[it2].x - path[it1].x) as f64;
    }
    a * 0.5
}

/// Clipper2Lib::StripDuplicates
fn strip_duplicates(path: &mut Path64, is_closed_path: bool) {
    path.dedup();
    if is_closed_path {
        while path.len() > 1 && path.last() == path.first() {
            path.pop();
        }
    }
}

/// Clipper2Lib::GetSegmentIntersectPt (PointD): `ip` is left alone for parallel lines.
fn get_segment_intersect_pt(
    ln1a: PointD,
    ln1b: PointD,
    ln2a: PointD,
    ln2b: PointD,
    ip: &mut PointD,
) {
    let dx1 = ln1b.x - ln1a.x;
    let dy1 = ln1b.y - ln1a.y;
    let dx2 = ln2b.x - ln2a.x;
    let dy2 = ln2b.y - ln2a.y;
    let det = dy1 * dx2 - dy2 * dx1;
    if det == 0.0 {
        return;
    }
    let t = ((ln1a.x - ln2a.x) * dy2 - (ln1a.y - ln2a.y) * dx2) / det;
    if t <= 0.0 {
        *ip = ln1a;
    } else if t >= 1.0 {
        *ip = ln1b;
    } else {
        ip.x = ln1a.x + t * dx1;
        ip.y = ln1a.y + t * dy1;
    }
}

/// Clipper2Lib::Ellipse (Point64)
fn ellipse(center: Point64, radius_x: f64, radius_y: f64, steps: usize) -> Path64 {
    if radius_x <= 0.0 {
        return Vec::new();
    }
    let radius_y = if radius_y <= 0.0 { radius_x } else { radius_y };
    let steps = if steps <= 2 {
        (PI * ((radius_x + radius_y) / 2.0).sqrt()) as usize
    } else {
        steps
    };
    let si = (2.0 * PI / steps as f64).sin();
    let co = (2.0 * PI / steps as f64).cos();
    let (mut dx, mut dy) = (co, si);
    let mut result = vec![pt64(center.x as f64 + radius_x, center.y as f64)];
    for _ in 1..steps {
        result.push(pt64(
            center.x as f64 + radius_x * dx,
            center.y as f64 + radius_y * dy,
        ));
        let x = dx * co - dy * si;
        dy = dy * co + dx * si;
        dx = x;
    }
    result
}

fn hypot(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// GetUnitNormal
fn get_unit_normal(pt1: Point64, pt2: Point64) -> PointD {
    if pt1 == pt2 {
        return PointD::new(0.0, 0.0);
    }
    let mut dx = (pt2.x - pt1.x) as f64;
    let mut dy = (pt2.y - pt1.y) as f64;
    let inverse_hypot = 1.0 / hypot(dx, dy);
    dx *= inverse_hypot;
    dy *= inverse_hypot;
    PointD::new(dy, -dx)
}

/// NormalizeVector
fn normalize_vector(vec: PointD) -> PointD {
    let h = hypot(vec.x, vec.y);
    if h.abs() < 0.001 {
        return PointD::new(0.0, 0.0);
    }
    let inverse_hypot = 1.0 / h;
    PointD::new(vec.x * inverse_hypot, vec.y * inverse_hypot)
}

/// GetPerpendic
fn get_perpendic(pt: Point64, norm: PointD, delta: f64) -> Point64 {
    pt64(pt.x as f64 + norm.x * delta, pt.y as f64 + norm.y * delta)
}

/// GetPerpendicD
fn get_perpendic_d(pt: Point64, norm: PointD, delta: f64) -> PointD {
    PointD::new(pt.x as f64 + norm.x * delta, pt.y as f64 + norm.y * delta)
}

/// Clipper2Lib::ClipperOffset::Group
#[derive(Clone, Debug)]
struct Group {
    paths_in: Paths64,
    lowest_path_idx: Option<usize>,
    is_reversed: bool,
    join_type: JoinType,
    end_type: EndType,
}

/// GetLowestClosedPathInfo
fn get_lowest_closed_path_info(paths: &[Path64]) -> (Option<usize>, bool) {
    let mut idx = None;
    let mut is_neg_area = false;
    let mut bot = Point64::new(i64::MAX, i64::MIN);
    for (i, path) in paths.iter().enumerate() {
        let mut a = f64::MAX;
        for &pt in path {
            if pt.y < bot.y || (pt.y == bot.y && pt.x >= bot.x) {
                continue;
            }
            if a == f64::MAX {
                a = area(path);
                if a == 0.0 {
                    break; // invalid closed path
                }
                is_neg_area = a < 0.0;
            }
            idx = Some(i);
            bot = pt;
        }
    }
    (idx, is_neg_area)
}

impl Group {
    /// ClipperOffset::Group::Group
    fn new(paths: &[Path64], join_type: JoinType, end_type: EndType) -> Self {
        let is_joined = end_type == EndType::Polygon || end_type == EndType::Joined;
        let mut paths_in = paths.to_vec();
        for p in &mut paths_in {
            strip_duplicates(p, is_joined);
        }
        let (mut lowest_path_idx, mut is_reversed) = (None, false);
        if end_type == EndType::Polygon {
            let (idx, neg) = get_lowest_closed_path_info(&paths_in);
            lowest_path_idx = idx;
            is_reversed = idx.is_some() && neg;
        }
        Group {
            paths_in,
            lowest_path_idx,
            is_reversed,
            join_type,
            end_type,
        }
    }
}

/// Clipper2Lib::ClipperOffset
#[derive(Debug)]
pub struct ClipperOffset {
    miter_limit: f64,
    arc_tolerance: f64,
    preserve_collinear: bool,
    reverse_solution: bool,
    groups: Vec<Group>,
    norms: Vec<PointD>,
    path_out: Path64,
    solution: Paths64,
    delta: f64,
    group_delta: f64,
    temp_lim: f64,
    steps_per_rad: f64,
    step_sin: f64,
    step_cos: f64,
    join_type: JoinType,
    end_type: EndType,
}

impl Default for ClipperOffset {
    /// ClipperOffset::ClipperOffset(2.0, 0.0, false, false)
    fn default() -> Self {
        ClipperOffset {
            miter_limit: 2.0,
            arc_tolerance: 0.0,
            preserve_collinear: false,
            reverse_solution: false,
            groups: Vec::new(),
            norms: Vec::new(),
            path_out: Vec::new(),
            solution: Vec::new(),
            delta: 0.0,
            group_delta: 0.0,
            temp_lim: 0.0,
            steps_per_rad: 0.0,
            step_sin: 0.0,
            step_cos: 0.0,
            join_type: JoinType::Bevel,
            end_type: EndType::Polygon,
        }
    }
}

impl ClipperOffset {
    /// ClipperOffset::AddPaths
    pub fn add_paths(&mut self, paths: &[Path64], join_type: JoinType, end_type: EndType) {
        if paths.is_empty() {
            return;
        }
        self.groups.push(Group::new(paths, join_type, end_type));
    }

    /// ClipperOffset::Execute(double, Paths64&)
    pub fn execute_paths(&mut self, delta: f64) -> Paths64 {
        let mut out = Vec::new();
        if let Some((mut c, fill)) = self.execute_internal(delta) {
            let mut open = Vec::new();
            c.execute_paths(ClipType::Union, fill, &mut out, &mut open);
        }
        out
    }

    /// ClipperOffset::Execute(double, PolyTree64&)
    pub fn execute_tree(&mut self, delta: f64, tree: &mut PolyTree64) {
        tree.clear();
        if let Some((mut c, fill)) = self.execute_internal(delta) {
            let mut open = Vec::new();
            c.execute_tree(ClipType::Union, fill, tree, &mut open);
        }
    }

    /// ClipperOffset::CheckReverseOrientation
    fn check_reverse_orientation(&self) -> bool {
        self.groups
            .iter()
            .find(|g| g.end_type == EndType::Polygon)
            .is_some_and(|g| g.is_reversed)
    }

    /// ClipperOffset::ExecuteInternal up to the clean-up union, which the caller runs (`None`: no solution).
    fn execute_internal(&mut self, delta: f64) -> Option<(Clipper64, FillRule)> {
        self.solution.clear();
        if self.groups.is_empty() {
            return None;
        }
        if delta.abs() < 0.5 {
            // offset is insignificant
            for g in &self.groups {
                self.solution.extend(g.paths_in.iter().cloned());
            }
        } else {
            self.temp_lim = if self.miter_limit <= 1.0 {
                2.0
            } else {
                2.0 / (self.miter_limit * self.miter_limit)
            };
            self.delta = delta;
            let groups = std::mem::take(&mut self.groups);
            let mut groups_back = Vec::with_capacity(groups.len());
            for g in groups {
                self.do_group_offset(&g);
                groups_back.push(g);
            }
            self.groups = groups_back;
        }
        if self.solution.is_empty() {
            return None;
        }
        let paths_reversed = self.check_reverse_orientation();
        // clean up self-intersections
        let mut c = Clipper64::new();
        c.set_preserve_collinear(self.preserve_collinear);
        // the solution should retain the orientation of the input
        c.set_reverse_solution(self.reverse_solution != paths_reversed);
        c.add_subject(&self.solution);
        let fill = if paths_reversed {
            FillRule::Negative
        } else {
            FillRule::Positive
        };
        Some((c, fill))
    }

    /// ClipperOffset::BuildNormals
    fn build_normals(&mut self, path: &[Point64]) {
        self.norms.clear();
        if path.is_empty() {
            return;
        }
        for w in path.windows(2) {
            self.norms.push(get_unit_normal(w[0], w[1]));
        }
        self.norms
            .push(get_unit_normal(path[path.len() - 1], path[0]));
    }

    fn push(&mut self, p: PointD) {
        self.path_out.push(pt64(p.x, p.y));
    }

    /// ClipperOffset::DoBevel
    fn do_bevel(&mut self, path: &[Point64], j: usize, k: usize) {
        let p = PointD::of(path[j]);
        let (pt1, pt2) = if j == k {
            let d = self.group_delta.abs();
            let n = self.norms[j];
            (
                PointD::new(p.x - d * n.x, p.y - d * n.y),
                PointD::new(p.x + d * n.x, p.y + d * n.y),
            )
        } else {
            (
                get_perpendic_d(path[j], self.norms[k], self.group_delta),
                get_perpendic_d(path[j], self.norms[j], self.group_delta),
            )
        };
        self.push(pt1);
        self.push(pt2);
    }

    /// ClipperOffset::DoSquare
    fn do_square(&mut self, path: &[Point64], j: usize, k: usize) {
        let (nj, nk) = (self.norms[j], self.norms[k]);
        let vec = if j == k {
            PointD::new(nj.y, -nj.x)
        } else {
            // GetAvgUnitVector
            let a = PointD::new(-nk.y, nk.x);
            let b = PointD::new(nj.y, -nj.x);
            normalize_vector(PointD::new(a.x + b.x, a.y + b.y))
        };
        let abs_delta = self.group_delta.abs();
        let gd = self.group_delta;
        // offset the original vertex delta units along the unit vector
        let o = PointD::of(path[j]);
        let q = PointD::new(o.x + abs_delta * vec.x, o.y + abs_delta * vec.y);
        // perpendicular vertices
        let pt1 = PointD::new(q.x + gd * vec.y, q.y + gd * -vec.x);
        let pt2 = PointD::new(q.x + gd * -vec.y, q.y + gd * vec.x);
        // 2 vertices along one edge offset
        let pt3 = get_perpendic_d(path[k], nk, gd);
        let pt4 = if j == k {
            PointD::new(pt3.x + vec.x * gd, pt3.y + vec.y * gd)
        } else {
            get_perpendic_d(path[j], nk, gd)
        };
        let mut pt = q;
        get_segment_intersect_pt(pt1, pt2, pt3, pt4, &mut pt);
        // the second intersect point through reflection
        let reflected = PointD::new(q.x + (q.x - pt.x), q.y + (q.y - pt.y));
        if j == k {
            self.push(reflected);
            self.push(pt);
        } else {
            self.push(pt);
            self.push(reflected);
        }
    }

    /// ClipperOffset::DoMiter
    fn do_miter(&mut self, path: &[Point64], j: usize, k: usize, cos_a: f64) {
        let q = self.group_delta / (cos_a + 1.0);
        let (nj, nk) = (self.norms[j], self.norms[k]);
        self.path_out.push(pt64(
            path[j].x as f64 + (nk.x + nj.x) * q,
            path[j].y as f64 + (nk.y + nj.y) * q,
        ));
    }

    /// ClipperOffset::DoRound
    fn do_round(&mut self, path: &[Point64], j: usize, k: usize, angle: f64) {
        let pt = path[j];
        let n = self.norms[k];
        let mut v = PointD::new(n.x * self.group_delta, n.y * self.group_delta);
        if j == k {
            v = PointD::new(-v.x, -v.y);
        }
        self.path_out
            .push(pt64(pt.x as f64 + v.x, pt.y as f64 + v.y));
        let steps = (self.steps_per_rad * angle.abs()).ceil() as i32;
        for _ in 1..steps {
            v = PointD::new(
                v.x * self.step_cos - self.step_sin * v.y,
                v.x * self.step_sin + v.y * self.step_cos,
            );
            self.path_out
                .push(pt64(pt.x as f64 + v.x, pt.y as f64 + v.y));
        }
        self.path_out
            .push(get_perpendic(path[j], self.norms[j], self.group_delta));
    }

    /// ClipperOffset::OffsetPoint
    fn offset_point(&mut self, path: &[Point64], j: usize, k: usize) {
        if path[j] == path[k] {
            return;
        }
        let (nj, nk) = (self.norms[j], self.norms[k]);
        // CrossProduct(vec1, vec2) and DotProduct(vec1, vec2)
        let sin_a = (nj.y * nk.x - nk.y * nj.x).clamp(-1.0, 1.0);
        let cos_a = nj.x * nk.x + nj.y * nk.y;
        if self.group_delta.abs() <= FLOATING_POINT_TOLERANCE {
            self.path_out.push(path[j]);
            return;
        }
        if cos_a > -0.999 && sin_a * self.group_delta < 0.0 {
            // concave: the negative region is removed by the finishing union
            self.path_out
                .push(get_perpendic(path[j], nk, self.group_delta));
            self.path_out.push(path[j]);
            self.path_out
                .push(get_perpendic(path[j], nj, self.group_delta));
        } else if cos_a > 0.999 && self.join_type != JoinType::Round {
            // almost straight
            self.do_miter(path, j, k, cos_a);
        } else if self.join_type == JoinType::Miter {
            if cos_a > self.temp_lim - 1.0 {
                self.do_miter(path, j, k, cos_a);
            } else {
                self.do_square(path, j, k);
            }
        } else if self.join_type == JoinType::Round {
            self.do_round(path, j, k, sin_a.atan2(cos_a));
        } else if self.join_type == JoinType::Bevel {
            self.do_bevel(path, j, k);
        } else {
            self.do_square(path, j, k);
        }
    }

    /// ClipperOffset::OffsetPolygon
    fn offset_polygon(&mut self, path: &[Point64]) {
        self.path_out.clear();
        let mut k = path.len().wrapping_sub(1);
        for j in 0..path.len() {
            self.offset_point(path, j, k);
            k = j;
        }
        self.solution.push(self.path_out.clone());
    }

    /// ClipperOffset::OffsetOpenJoined
    fn offset_open_joined(&mut self, path: &[Point64]) {
        self.offset_polygon(path);
        let mut reverse_path = path.to_vec();
        reverse_path.reverse();
        // rebuild normals
        self.norms.reverse();
        let first = self.norms[0];
        self.norms.push(first);
        self.norms.remove(0);
        for n in &mut self.norms {
            *n = PointD::new(-n.x, -n.y);
        }
        self.offset_polygon(&reverse_path);
    }

    /// The end cap of `OffsetOpenPath` at `i`.
    fn do_cap(&mut self, path: &[Point64], i: usize) {
        if self.group_delta.abs() <= FLOATING_POINT_TOLERANCE {
            self.path_out.push(path[i]);
            return;
        }
        match self.end_type {
            EndType::Butt => self.do_bevel(path, i, i),
            EndType::Round => self.do_round(path, i, i, PI),
            _ => self.do_square(path, i, i),
        }
    }

    /// ClipperOffset::OffsetOpenPath. Like the original, `path_out` is not cleared here (the group loop clears it).
    fn offset_open_path(&mut self, path: &[Point64]) {
        self.do_cap(path, 0);
        let high = path.len() - 1;
        // the left side going forward
        let mut k = 0;
        for j in 1..high {
            self.offset_point(path, j, k);
            k = j;
        }
        // reverse normals
        for i in (1..=high).rev() {
            self.norms[i] = PointD::new(-self.norms[i - 1].x, -self.norms[i - 1].y);
        }
        self.norms[0] = self.norms[high];
        self.do_cap(path, high);
        let mut k = high;
        for j in (1..high).rev() {
            self.offset_point(path, j, k);
            k = j;
        }
        self.solution.push(self.path_out.clone());
    }

    /// ClipperOffset::DoGroupOffset
    fn do_group_offset(&mut self, group: &Group) {
        if group.end_type == EndType::Polygon {
            // a straight path (2 points) can also be 'polygon' offset, its ends treated as 180 degree joins
            if group.lowest_path_idx.is_none() {
                self.delta = self.delta.abs();
            }
            self.group_delta = if group.is_reversed {
                -self.delta
            } else {
                self.delta
            };
        } else {
            self.group_delta = self.delta.abs();
        }
        let abs_delta = self.group_delta.abs();
        self.join_type = group.join_type;
        self.end_type = group.end_type;

        if group.join_type == JoinType::Round || group.end_type == EndType::Round {
            let arc_tol = if self.arc_tolerance > FLOATING_POINT_TOLERANCE {
                abs_delta.min(self.arc_tolerance)
            } else {
                abs_delta * ARC_CONST
            };
            let steps_per_360 = (PI / (1.0 - arc_tol / abs_delta).acos()).min(abs_delta * PI);
            self.step_sin = (2.0 * PI / steps_per_360).sin();
            self.step_cos = (2.0 * PI / steps_per_360).cos();
            if self.group_delta < 0.0 {
                self.step_sin = -self.step_sin;
            }
            self.steps_per_rad = steps_per_360 / (2.0 * PI);
        }

        for path in &group.paths_in {
            self.path_out.clear();
            if path.len() == 1 {
                if self.group_delta < 1.0 {
                    continue;
                }
                // a single vertex: a circle or a square
                let pt = path[0];
                self.path_out = if group.join_type == JoinType::Round {
                    let steps = if self.steps_per_rad > 0.0 {
                        (self.steps_per_rad * 2.0 * PI).ceil() as usize
                    } else {
                        0
                    };
                    ellipse(pt, abs_delta, abs_delta, steps)
                } else {
                    let d = i64::from(abs_delta.ceil() as i32);
                    let r = Rect64::new(pt.x - d, pt.y - d, pt.x + d, pt.y + d);
                    vec![
                        Point64::new(r.left, r.top),
                        Point64::new(r.right, r.top),
                        Point64::new(r.right, r.bottom),
                        Point64::new(r.left, r.bottom),
                    ]
                };
                self.solution.push(self.path_out.clone());
                continue;
            }
            if path.len() == 2 && group.end_type == EndType::Joined {
                self.end_type = if group.join_type == JoinType::Round {
                    EndType::Round
                } else {
                    EndType::Square
                };
            }
            self.build_normals(path);
            match self.end_type {
                EndType::Polygon => self.offset_polygon(path),
                EndType::Joined => self.offset_open_joined(path),
                _ => self.offset_open_path(path),
            }
        }
    }
}
