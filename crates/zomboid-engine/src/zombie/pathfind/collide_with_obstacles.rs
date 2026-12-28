//! zombie.pathfind.CollideWithObstacles.resolveCollision(chr, nx, ny, finalPos): a character on foot slides along the
//! vehicles and the walls. The original's object pools are indices into `Vec`s here, new for each call; the debug lines
//! are left out. The `zombieai` oracle runs it at walls, none runs it at vehicles.
#![allow(clippy::neg_cmp_op_on_partial_ord)] // the comparisons as written in Java: a NaN takes the same branch
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::iso::vector2::Vector2;

/// What the collision reads of a BaseVehicle with a script.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollidingVehicle {
    /// The chunk that holds it (`IsoChunk.vehicles`)
    pub chunk: (i32, i32),
    /// The square under it
    pub square: (i32, i32, i32),
    /// BaseVehicle.getZ
    pub z: f32,
    /// BaseVehicle.getPoly
    pub poly: [Vector2; 4],
    /// BaseVehicle.getPolyPlusRadius
    pub plus_radius: [Vector2; 4],
    /// The corners of `shadowCoord`, which a door asks
    pub shadow: [Vector2; 4],
}

impl CollidingVehicle {
    /// zombie.vehicles.BaseVehicle.testCollisionWithCharacter, whether it finds a place: a circle that reaches the box of
    /// the vehicle. The box is `poly` in the world here, the original turns the circle into the vehicle's space.
    pub fn touches(&self, x: f32, y: f32, radius: f32) -> bool {
        if contains_point(&self.poly, x, y) {
            return true;
        }
        (0..4).any(|i| {
            let (a, b) = (&self.poly[i], &self.poly[(i + 1) % 4]);
            let (ex, ey) = (b.x - a.x, b.y - a.y);
            let along = ((x - a.x) * ex + (y - a.y) * ey) / (ex * ex + ey * ey);
            let along = along.clamp(0.0, 1.0);
            let (dx, dy) = (x - (a.x + ex * along), y - (a.y + ey * along));
            dx * dx + dy * dy < radius * radius
        })
    }
}

/// zombie.pathfind.VehiclePoly.containsPoint
pub fn contains_point(q: &[Vector2; 4], x: f32, y: f32) -> bool {
    let left = |a: Vector2, b: Vector2| (b.x - a.x) * (y - a.y) - (x - a.x) * (b.y - a.y);
    let mut wn = 0;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        if a.y <= y {
            if b.y > y && left(a, b) > 0.0 {
                wn += 1;
            }
        } else if b.y <= y && left(a, b) < 0.0 {
            wn -= 1;
        }
    }
    wn != 0
}

/// zombie.core.math.PZMath.lineSegmentsIntersect
fn line_segments_intersect(a: Vector2, b: Vector2, c: Vector2, d: Vector2) -> bool {
    let det = (d.y - c.y) * (b.x - a.x) - (d.x - c.x) * (b.y - a.y);
    if det == 0.0 {
        return false;
    }
    let (yd, xd) = (a.y - c.y, a.x - c.x);
    let ua = ((d.x - c.x) * yd - (d.y - c.y) * xd) / det;
    let ub = ((b.x - a.x) * yd - (b.y - a.y) * xd) / det;
    !(ua < 0.0) && !(ua > 1.0) && !(ub < 0.0) && !(ub > 1.0)
}

/// The vehicle part of zombie.pathfind.LineClearCollideMain.isNotClearOld: an edge of the vehicle's `poly` crosses one
/// of the line made 0.15 wide on each side.
pub fn edges_cross_line(poly: &[Vector2; 4], from: [f32; 2], to: [f32; 2]) -> bool {
    let (px, py) = (to[1] - from[1], -(to[0] - from[0]));
    let side = |s: f32| {
        let mut v = Vector2::new(s * px, s * py);
        v.normalize();
        let at = |p: [f32; 2]| Vector2::new(p[0] + v.x * 0.15, p[1] + v.y * 0.15);
        (at(from), at(to))
    };
    let ((p0, p1), (p2, p3)) = (side(1.0), side(-1.0));
    let line = [p0, p1, p3, p2];
    (0..4).any(|i| {
        (0..4).any(|j| {
            let (a, b) = (line[i], line[(i + 1) % 4]);
            line_segments_intersect(a, b, poly[j], poly[(j + 1) % 4])
        })
    })
}

impl CollidingVehicle {
    /// The vehicle part of LineClearCollideMain.canStandAtOld: a character cannot stand there
    pub fn covers(&self, x: f32, y: f32, z: i32) -> bool {
        fastfloor(self.z) == z && contains_point(&self.plus_radius, x, y)
    }
    /// The vehicle part of LineClearCollideMain.isNotClearOld
    pub fn blocks_line(&self, from: [f32; 2], to: [f32; 2], z: i32) -> bool {
        self.covers(to[0], to[1], z) || edges_cross_line(&self.poly, from, to)
    }
}

/// CollideWithObstacles.ImmutableRectF
#[derive(Clone, Copy, Default)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn contains_point(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && self.right() > o.x && self.y < o.bottom() && self.bottom() > o.y
    }
}

/// CollideWithObstacles.CCNode
struct Node {
    x: f32,
    y: f32,
    ignore: bool,
    edges: Vec<usize>,
    visible: Vec<usize>,
}

/// CollideWithObstacles.CCEdge
struct Edge {
    node1: usize,
    node2: usize,
    obstacle: usize,
    intersections: Vec<usize>,
    normal: Vector2,
}

impl Edge {
    fn has_node(&self, n: usize) -> bool {
        n == self.node1 || n == self.node2
    }
}

/// CollideWithObstacles.CCObstacle
#[derive(Default)]
struct Obstacle {
    edges: Vec<usize>,
    bounds: Rect,
}

/// CollideWithObstacles.CCIntersection
struct Intersection {
    edge1: usize,
    edge2: usize,
    dist1: f32,
    dist2: f32,
    node_split: usize,
}

/// CollideWithObstacles.CCObjectOutline; its `x`, `y` are its place in `oo`
#[derive(Clone, Copy, Default)]
struct Outline {
    nw: bool,
    nw_w: bool,
    nw_n: bool,
    nw_e: bool,
    nw_s: bool,
    w_w: bool,
    w_e: bool,
    n_n: bool,
    n_s: bool,
}

/// `oo`
type Outlines = [[Outline; 5]; 5];

fn outline(oo: &mut Outlines, x: i32, y: i32) -> Option<&mut Outline> {
    let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    oo.get_mut(x)?.get_mut(y)
}

/// CollideWithObstacles.CCObjectOutline.setSolid
fn set_solid(oo: &mut Outlines, x: i32, y: i32) {
    set_west(oo, x, y);
    set_north(oo, x, y);
    set_west(oo, x + 1, y);
    set_north(oo, x, y + 1);
}

/// CollideWithObstacles.CCObjectOutline.setWest (`wCutoff` is never set: the original tests null inside null)
fn set_west(oo: &mut Outlines, x: i32, y: i32) {
    if let Some(f) = outline(oo, x, y) {
        if f.nw {
            f.nw_s = false;
        } else {
            f.nw = true;
            f.nw_w = true;
            f.nw_n = true;
            f.nw_e = true;
            f.nw_s = false;
        }
        f.w_w = true;
        f.w_e = true;
    }
    if let Some(f) = outline(oo, x, y + 1) {
        if f.nw {
            f.nw_n = false;
        } else {
            f.nw = true;
            f.nw_n = false;
            f.nw_w = true;
            f.nw_e = true;
            f.nw_s = true;
        }
    }
}

/// CollideWithObstacles.CCObjectOutline.setNorth (`nCutoff` is never set either)
fn set_north(oo: &mut Outlines, x: i32, y: i32) {
    if let Some(f) = outline(oo, x, y) {
        if f.nw {
            f.nw_e = false;
        } else {
            f.nw = true;
            f.nw_w = true;
            f.nw_n = true;
            f.nw_e = false;
            f.nw_s = true;
        }
        f.n_n = true;
        f.n_s = true;
    }
    if let Some(f) = outline(oo, x + 1, y) {
        if f.nw {
            f.nw_w = false;
        } else {
            f.nw = true;
            f.nw_n = true;
            f.nw_w = false;
            f.nw_e = true;
            f.nw_s = true;
        }
    }
}

/// CollideWithObstacles
#[derive(Default)]
struct Collider {
    pool: Vec<Node>,
    edges: Vec<Edge>,
    nodes: Vec<usize>,
    obstacles: Vec<Obstacle>,
    intersection_pool: Vec<Intersection>,
    intersections: Vec<usize>,
    /// `obstacleTraceNodes`
    trace_nodes: Vec<usize>,
    oo: Outlines,
}

impl Collider {
    fn node(&mut self, x: f32, y: f32) -> usize {
        self.pool.push(Node {
            x,
            y,
            ignore: false,
            edges: Vec::new(),
            visible: Vec::new(),
        });
        self.pool.len() - 1
    }

    /// CCEdge.init
    fn edge(&mut self, node1: usize, node2: usize, obstacle: usize) -> usize {
        let id = self.edges.len();
        self.pool[node1].edges.push(id);
        self.pool[node2].edges.push(id);
        let (a, b) = (&self.pool[node1], &self.pool[node2]);
        let normal = normal_of(b.x - a.x, b.y - a.y);
        self.edges.push(Edge {
            node1,
            node2,
            obstacle,
            intersections: Vec::new(),
            normal,
        });
        id
    }

    /// CCEdge.split
    fn split_edge(&mut self, edge: usize, node_split: usize) {
        let (node2, obstacle) = (self.edges[edge].node2, self.edges[edge].obstacle);
        let new = self.edge(node_split, node2, obstacle);
        let list = &mut self.obstacles[obstacle].edges;
        let at = list.iter().position(|&e| e == edge).map_or(0, |i| i + 1);
        list.insert(at, new);
        let of = &mut self.pool[node2].edges;
        if let Some(i) = of.iter().position(|&e| e == edge) {
            of.remove(i);
        }
        self.edges[edge].node2 = node_split;
        self.pool[node_split].edges.push(edge);
    }

    /// CCIntersection.split
    fn split(&mut self, intersection: usize, edge: usize) {
        let n = self.intersection_pool[intersection].node_split;
        let e = &self.edges[edge];
        if e.has_node(n) {
            return;
        }
        let at = |i: usize| (self.pool[i].x, self.pool[i].y);
        if at(e.node1) == at(n) || at(e.node2) == at(n) {
            return;
        }
        self.split_edge(edge, n);
    }

    /// CCEdge.closestPoint
    fn closest_point(&self, edge: usize, x3: f32, y3: f32) -> (Option<usize>, Vector2) {
        let e = &self.edges[edge];
        let (n1, n2) = (&self.pool[e.node1], &self.pool[e.node2]);
        let (x1, y1, x2, y2) = (n1.x, n1.y, n2.x, n2.y);
        let (dx, dy) = (f64::from(x2 - x1), f64::from(y2 - y1));
        let u = f64::from((x3 - x1) * (x2 - x1) + (y3 - y1) * (y2 - y1)) / (dx * dx + dy * dy);
        if u <= 0.001 {
            (Some(e.node1), Vector2::new(x1, y1))
        } else if u >= 0.999 {
            (Some(e.node2), Vector2::new(x2, y2))
        } else {
            let xu = f64::from(x1) + u * dx;
            let yu = f64::from(y1) + u * dy;
            (None, Vector2::new(xu as f32, yu as f32))
        }
    }

    /// `edge.node1.visible.contains(edge.node2)`
    fn shown(&self, edge: usize) -> bool {
        let e = &self.edges[edge];
        self.pool[e.node1].visible.contains(&e.node2)
    }

    /// CCObstacle.calcBounds
    fn calc_bounds(&mut self, obstacle: usize) {
        // Float.MIN_VALUE: the smallest positive float, as the original writes it
        let min_value = f32::from_bits(1);
        let (mut min_x, mut min_y, mut max_x, mut max_y) =
            (f32::MAX, f32::MAX, min_value, min_value);
        for &e in &self.obstacles[obstacle].edges {
            let n = &self.pool[self.edges[e].node1];
            min_x = min_x.min(n.x);
            min_y = min_y.min(n.y);
            max_x = max_x.max(n.x);
            max_y = max_y.max(n.y);
        }
        self.obstacles[obstacle].bounds = Rect {
            x: min_x - 0.01,
            y: min_y - 0.01,
            w: max_x - min_x + 0.02,
            h: max_y - min_y + 0.02,
        };
    }

    /// CCObstacle.hasNode
    fn obstacle_has_node(&self, obstacle: usize, node: usize) -> bool {
        let edges = &self.obstacles[obstacle].edges;
        edges.iter().any(|&e| self.edges[e].has_node(node))
    }

    /// CCObstacle.isPointInside with flags 0
    fn is_point_inside(&self, obstacle: usize, x: f32, y: f32) -> bool {
        let mut wn = 0;
        for &e in &self.obstacles[obstacle].edges {
            let (a, b) = (
                &self.pool[self.edges[e].node1],
                &self.pool[self.edges[e].node2],
            );
            let left = (b.x - a.x) * (y - a.y) - (x - a.x) * (b.y - a.y);
            if a.y <= y {
                if b.y > y && left > 0.0 {
                    wn += 1;
                }
            } else if b.y <= y && left < 0.0 {
                wn -= 1;
            }
        }
        wn != 0
    }

    /// CCObstacle.isNodeInsideOf
    fn is_node_inside_of(&self, obstacle: usize, node: usize) -> bool {
        let (x, y) = (self.pool[node].x, self.pool[node].y);
        !self.obstacle_has_node(obstacle, node)
            && self.obstacles[obstacle].bounds.contains_point(x, y)
            && self.is_point_inside(obstacle, x, y)
    }

    /// CollideWithObstacles.getObstaclesInRect with getVehiclesInRect
    #[allow(clippy::too_many_arguments)]
    fn get_obstacles_in_rect(
        &mut self,
        g: &dyn GetSquare,
        vehicles: &[CollidingVehicle],
        (x1, y1, x2, y2): (f32, f32, f32, f32),
        (chr_x, chr_y): (i32, i32),
        z: i32,
    ) {
        let move_bounds = Rect {
            x: x1 - 1.0,
            y: y1 - 1.0,
            w: x2 - x1 + 2.0,
            h: y2 - y1 + 2.0,
        };
        let from = (x1 - 1.0 - 4.0, y1 - 1.0 - 4.0);
        let to = (x2 + 2.0 + 8.0, y2 + 2.0 + 8.0);
        let (chunk_x1, chunk_y1) = (fastfloor(from.0 / 8.0), fastfloor(from.1 / 8.0));
        let chunk_x2 = f64::from(to.0 / 8.0).ceil() as i32;
        let chunk_y2 = f64::from(to.1 / 8.0).ceil() as i32;
        for cy in chunk_y1..chunk_y2 {
            for cx in chunk_x1..chunk_x2 {
                for v in vehicles {
                    if v.chunk == (cx, cy) && fastfloor(v.z) == z {
                        self.add_vehicle(v, &move_bounds);
                    }
                }
            }
        }
        if self.obstacles.is_empty() {
            return;
        }
        let (left, top) = (chr_x - 2, chr_y - 2);
        let (right, bottom) = (chr_x + 2 + 1, chr_y + 2 + 1);
        for x in 0..5i32 {
            for y in 0..5i32 {
                self.oo[x as usize][y as usize] = Outline::default();
            }
        }
        for y in top..bottom - 1 {
            for x in left..right - 1 {
                self.add_square(g, (x, y, z), (left, top, right, bottom));
            }
        }
        for y in 0..bottom - top {
            for x in 0..right - left {
                let Some(f) = outline(&mut self.oo, x, y).map(|f| *f) else {
                    continue;
                };
                if !(f.nw && f.nw_w && f.nw_n) {
                    continue;
                }
                self.trace(x, y);
                if !self.trace_nodes.is_empty() {
                    self.add_traced(left, top);
                }
            }
        }
    }

    /// The loop over `vehicles` in getObstaclesInRect
    fn add_vehicle(&mut self, v: &CollidingVehicle, move_bounds: &Rect) {
        let p = &v.plus_radius;
        let x_min = p[0].x.min(p[1].x.min(p[2].x.min(p[3].x)));
        let y_min = p[0].y.min(p[1].y.min(p[2].y.min(p[3].y)));
        let x_max = p[0].x.max(p[1].x.max(p[2].x.max(p[3].x)));
        let y_max = p[0].y.max(p[1].y.max(p[2].y.max(p[3].y)));
        let bounds = Rect {
            x: x_min,
            y: y_min,
            w: x_max - x_min,
            h: y_max - y_min,
        };
        if !move_bounds.intersects(&bounds) {
            return;
        }
        let n = p.map(|c| self.node(c.x, c.y));
        let obstacle = self.obstacles.len();
        self.obstacles.push(Obstacle::default());
        for i in 0..4 {
            let e = self.edge(n[i], n[(i + 1) % 4], obstacle);
            self.obstacles[obstacle].edges.push(e);
        }
        self.calc_bounds(obstacle);
        self.nodes.extend(n);
    }

    /// The loop over the squares in getObstaclesInRect
    fn add_square(
        &mut self,
        g: &dyn GetSquare,
        (x, y, z): (i32, i32, i32),
        (left, top, right, bottom): (i32, i32, i32, i32),
    ) {
        let Some(s) = g.get_grid_square(x, y, z) else {
            return;
        };
        let oo = &mut self.oo;
        if s.has(F::solid)
            || s.has(F::solidtrans) && !s.is_adjacent_to_window(g) && !s.is_adjacent_to_hoppable(g)
            || s.has_type(T::stairsMN)
            || s.has_type(T::stairsTN)
            || s.has_type(T::stairsMW)
            || s.has_type(T::stairsTW)
        {
            set_solid(oo, x - left, y - top);
        }
        let mut collide_w = s.has(F::collideW);
        if s.has(F::windowW) || s.has(F::WindowW) {
            collide_w = true;
        }
        if collide_w && s.has(F::doorW) {
            collide_w = false;
        }
        let mut collide_n = s.has(F::collideN);
        if s.has(F::windowN) || s.has(F::WindowN) {
            collide_n = true;
        }
        if collide_n && s.has(F::doorN) {
            collide_n = false;
        }
        if collide_w || s.has_blocked_door(false) || s.has_type(T::stairsBN) {
            set_west(oo, x - left, y - top);
        }
        if collide_n || s.has_blocked_door(true) || s.has_type(T::stairsBW) {
            set_north(oo, x - left, y - top);
        }
        if s.has_type(T::stairsBN) && x != right - 2 {
            if g.get_grid_square(x + 1, y, z).is_some() {
                set_west(oo, x + 1 - left, y - top);
            }
        } else if s.has_type(T::stairsBW)
            && y != bottom - 2
            && g.get_grid_square(x, y + 1, z).is_some()
        {
            set_north(oo, x - left, y + 1 - top);
        }
    }

    /// The obstacle of a traced outline in getObstaclesInRect
    fn add_traced(&mut self, left: i32, top: i32) {
        let traced = std::mem::take(&mut self.trace_nodes);
        let obstacle = self.obstacles.len();
        self.obstacles.push(Obstacle::default());
        let node0 = traced[traced.len() - 1];
        for i in (1..traced.len()).rev() {
            let (node1, node2) = (traced[i], traced[i - 1]);
            self.pool[node1].x += left as f32;
            self.pool[node1].y += top as f32;
            let e = self.edge(node1, node2, obstacle);
            let (dx, dy) = if node2 == node0 {
                (0.0, 0.0)
            } else {
                (left as f32, top as f32)
            };
            let (n1, n2) = (&self.pool[node1], &self.pool[node2]);
            let (n2x, n2y) = (n2.x + dx, n2.y + dy);
            self.edges[e].normal = normal_of(n2x - n1.x, n2y - n1.y);
            self.obstacles[obstacle].edges.push(e);
            self.nodes.push(node1);
        }
        self.calc_bounds(obstacle);
    }

    /// CollideWithObstacles.checkEdgeIntersection
    fn check_edge_intersection(&mut self) {
        for i in 0..self.obstacles.len() {
            for j in i + 1..self.obstacles.len() {
                if !self.obstacles[i]
                    .bounds
                    .intersects(&self.obstacles[j].bounds)
                {
                    continue;
                }
                for k in 0..self.obstacles[i].edges.len() {
                    let edge1 = self.obstacles[i].edges[k];
                    for m in 0..self.obstacles[j].edges.len() {
                        let edge2 = self.obstacles[j].edges[m];
                        let Some(it) = self.get_intersection(edge1, edge2) else {
                            continue;
                        };
                        self.edges[edge1].intersections.push(it);
                        self.edges[edge2].intersections.push(it);
                        let n = self.intersection_pool[it].node_split;
                        if !self.edges[edge1].has_node(n) && !self.edges[edge2].has_node(n) {
                            self.nodes.push(n);
                        }
                        self.intersections.push(it);
                    }
                }
            }
        }
        for i in 0..self.obstacles.len() {
            for j in (0..self.obstacles[i].edges.len()).rev() {
                let edge = self.obstacles[i].edges[j];
                if self.edges[edge].intersections.is_empty() {
                    continue;
                }
                // CompareIntersection
                let mut sorted = std::mem::take(&mut self.edges[edge].intersections);
                let dist = |i: usize| {
                    let o = &self.intersection_pool[i];
                    if edge == o.edge1 {
                        o.dist1
                    } else {
                        o.dist2
                    }
                };
                sorted.sort_by(|&a, &b| {
                    dist(a)
                        .partial_cmp(&dist(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                for &it in sorted.iter().rev() {
                    self.split(it, edge);
                }
                self.edges[edge].intersections = sorted;
            }
        }
    }

    /// CollideWithObstacles.getIntersection
    fn get_intersection(&mut self, edge1: usize, edge2: usize) -> Option<usize> {
        let (e1, e2) = (&self.edges[edge1], &self.edges[edge2]);
        let ends = ([e1.node1, e1.node2], [e2.node1, e2.node2]);
        let at = |n: usize| (self.pool[n].x, self.pool[n].y);
        let ((x1, y1), (x2, y2)) = (at(ends.0[0]), at(ends.0[1]));
        let ((x3, y3), (x4, y4)) = (at(ends.1[0]), at(ends.1[1]));
        let denom = f64::from((y4 - y3) * (x2 - x1) - (x4 - x3) * (y2 - y1));
        if denom > -0.01 && denom < 0.01 {
            return None;
        }
        let ua = f64::from((x4 - x3) * (y1 - y3) - (y4 - y3) * (x1 - x3)) / denom;
        let ub = f64::from((x2 - x1) * (y1 - y3) - (y2 - y1) * (x1 - x3)) / denom;
        if !((0.0..=1.0).contains(&ua) && (0.0..=1.0).contains(&ub)) {
            return None;
        }
        let x = (f64::from(x1) + ua * f64::from(x2 - x1)) as f32;
        let y = (f64::from(y1) + ua * f64::from(y2 - y1)) as f32;
        let near = |u: f64, n: [usize; 2]| {
            if u < f64::from(0.01f32) {
                Some(n[0])
            } else if u > f64::from(0.99f32) {
                Some(n[1])
            } else {
                None
            }
        };
        let (node1, node2) = (near(ua, ends.0), near(ub, ends.1));
        let add = |c: &mut Collider, node_split: usize| {
            c.intersection_pool.push(Intersection {
                edge1,
                edge2,
                dist1: ua as f32,
                dist2: ub as f32,
                node_split,
            });
            c.intersection_pool.len() - 1
        };
        match (node1, node2) {
            (Some(n1), Some(n2)) => {
                let it = add(self, n1);
                self.edges[edge1].intersections.push(it);
                self.intersections.push(it);
                let it = add(self, n2);
                self.edges[edge2].intersections.push(it);
                self.intersections.push(it);
                None
            }
            (None, None) => {
                let n = self.node(x, y);
                Some(add(self, n))
            }
            (Some(n), None) | (None, Some(n)) => Some(add(self, n)),
        }
    }

    /// CollideWithObstacles.checkNodesInObstacles
    fn check_nodes_in_obstacles(&mut self) {
        for i in 0..self.nodes.len() {
            let node = self.nodes[i];
            for obstacle in 0..self.obstacles.len() {
                // only the first intersection at the node is asked
                let first = self
                    .intersections
                    .iter()
                    .map(|&i| &self.intersection_pool[i])
                    .find(|i| i.node_split == node);
                let is_intersect = first.is_some_and(|i| {
                    self.edges[i.edge1].obstacle == obstacle
                        || self.edges[i.edge2].obstacle == obstacle
                });
                if !is_intersect && self.is_node_inside_of(obstacle, node) {
                    self.pool[node].ignore = true;
                    break;
                }
            }
        }
    }

    /// CollideWithObstacles.isVisible
    fn is_visible(&self, a: usize, b: usize) -> bool {
        let of = |n: usize| self.pool[n].edges.iter().map(|&e| &self.edges[e]);
        if of(a).any(|e| e.has_node(b)) {
            // CCNode.onSameShapeButDoesNotShareAnEdge
            let mut obstacles = Vec::new();
            for e in of(a) {
                if !obstacles.contains(&e.obstacle) {
                    obstacles.push(e.obstacle);
                }
            }
            !obstacles.iter().any(|&o| {
                self.obstacle_has_node(o, b)
                    && !self.obstacles[o]
                        .edges
                        .iter()
                        .any(|&e| self.edges[e].has_node(a) && self.edges[e].has_node(b))
            })
        } else {
            // CCNode.sharesShape
            !of(a).any(|e| of(b).any(|o| e.obstacle == o.obstacle))
        }
    }

    /// CollideWithObstacles.calculateNodeVisibility
    fn calculate_node_visibility(&mut self) {
        for o in 0..self.obstacles.len() {
            for i in 0..self.obstacles[o].edges.len() {
                let e = &self.edges[self.obstacles[o].edges[i]];
                let (a, b) = (e.node1, e.node2);
                if !self.pool[a].ignore && !self.pool[b].ignore && self.is_visible(a, b) {
                    self.pool[a].visible.push(b);
                    self.pool[b].visible.push(a);
                }
            }
        }
    }

    /// CCNode.getNormalAndEdgeVectors
    fn get_normal_and_edge_vectors(&self, node: usize) -> Option<(Vector2, Vector2)> {
        let (mut edge1, mut edge2): (Option<&Edge>, Option<&Edge>) = (None, None);
        for &e in &self.pool[node].edges {
            if !self.shown(e) {
                continue;
            }
            let e = &self.edges[e];
            match edge1 {
                None => edge1 = Some(e),
                Some(e1) if !e1.has_node(e.node1) || !e1.has_node(e.node2) => edge2 = Some(e),
                Some(_) => {}
            }
        }
        let (e1, e2) = (edge1?, edge2?);
        let mut normal = Vector2::new(e1.normal.x + e2.normal.x, e1.normal.y + e2.normal.y);
        normal.normalize();
        let (a, b) = (&self.pool[e1.node1], &self.pool[e1.node2]);
        let mut edge_vec = if e1.node1 == node {
            Vector2::new(b.x - a.x, b.y - a.y)
        } else {
            Vector2::new(a.x - b.x, a.y - b.y)
        };
        edge_vec.normalize();
        Some((normal, edge_vec))
    }

    /// `nodeNormal.dot(move) + 0.05F >= nodeNormal.dot(edgeVec)`; None without the two edges
    fn leaves_node(&self, node: usize, mv: &Vector2) -> Option<bool> {
        let (normal, edge_vec) = self.get_normal_and_edge_vectors(node)?;
        Some(dot(&normal, mv) + 0.05 >= dot(&normal, &edge_vec))
    }

    /// CollideWithObstacles.resolveCollision(x1, y1, z1, x2, y2, finalPos), after the obstacles are known
    fn resolve(&self, (x1, y1): (f32, f32), (x2, y2): (f32, f32), mv: &Vector2) -> (f32, f32) {
        let (mut closest_edge, mut node_at_xy, _) = self.edge_around(x1, y1);
        if closest_edge.is_some_and(|e| dot(&self.edges[e].normal, mv) >= 0.01) {
            closest_edge = None;
        }
        if node_at_xy.is_some_and(|n| self.leaves_node(n, mv) == Some(true)) {
            node_at_xy = None;
            closest_edge = None;
        }
        if closest_edge.is_none() {
            (closest_edge, node_at_xy) = self.first_crossed((x1, y1), (x2, y2), mv);
        }
        if let (Some(node), Some(edge1)) = (node_at_xy, closest_edge) {
            if let Some(edge2) = self.other_edge(node, edge1) {
                let e = &self.edges[edge2];
                let other = if node == e.node1 { e.node2 } else { e.node1 };
                let (o, n) = (&self.pool[other], &self.pool[node]);
                let mut edge_vec = Vector2::new(o.x - n.x, o.y - n.y);
                edge_vec.normalize();
                if dot(mv, &edge_vec) >= 0.0 {
                    closest_edge = Some(edge2);
                }
            }
        }
        match closest_edge {
            Some(e) => {
                let c = self.closest_point(e, x2, y2).1;
                (c.x, c.y)
            }
            None => (x2, y2),
        }
    }

    /// zombie.pathfind.CollideWithObstacles.resolveCollision(x1, y1, z1, radius, finalPos) once the obstacles are known:
    /// None when it does not collide.
    fn resolve_radius(
        &self,
        (x1, y1): (f32, f32),
        radius: f32,
        mv: &Vector2,
    ) -> Option<(f32, f32)> {
        let (closest_edge, node_at_xy, closest_dist) = self.edge_around(x1, y1);
        if let Some(n) = node_at_xy {
            if self.leaves_node(n, mv) == Some(true) {
                return None;
            }
        }
        let edge = closest_edge?;
        // the original compares the squared distance
        if closest_dist > f64::from(radius) {
            return None;
        }
        let pc = self.closest_point(edge, x1, y1).1;
        let vc = match node_at_xy.and_then(|n| self.get_normal_and_edge_vectors(n)) {
            Some((normal, _)) => normal,
            None => self.edges[edge].normal,
        };
        if (pc.x - x1) * vc.x + (pc.y - y1) * vc.y < 0.0 {
            return None;
        }
        Some((pc.x + vc.x * radius, pc.y + vc.y * radius))
    }

    /// The nearest shown edge of the obstacles (x1, y1) is inside of, the node when that is nearest, and the squared
    /// distance
    fn edge_around(&self, x1: f32, y1: f32) -> (Option<usize>, Option<usize>, f64) {
        let mut closest_edge: Option<usize> = None;
        let mut node_at_xy: Option<usize> = None;
        let mut closest_dist = f64::MAX;
        for o in 0..self.obstacles.len() {
            if !self.is_point_inside(o, x1, y1) {
                continue;
            }
            for &e in &self.obstacles[o].edges {
                if !self.shown(e) {
                    continue;
                }
                let (node, c) = self.closest_point(e, x1, y1);
                let dist_sq = f64::from((x1 - c.x) * (x1 - c.x) + (y1 - c.y) * (y1 - c.y));
                if dist_sq < closest_dist {
                    closest_dist = dist_sq;
                    closest_edge = Some(e);
                    node_at_xy = node;
                }
            }
        }
        (closest_edge, node_at_xy, closest_dist)
    }

    /// The edge the step crosses first, and the node it crosses at
    fn first_crossed(
        &self,
        (x1, y1): (f32, f32),
        (x2, y2): (f32, f32),
        mv: &Vector2,
    ) -> (Option<usize>, Option<usize>) {
        let (mut closest_edge, mut node_at_xy) = (None, None);
        let mut closest = f64::MAX;
        for o in &self.obstacles {
            for &id in &o.edges {
                if !self.shown(id) {
                    continue;
                }
                let e = &self.edges[id];
                let (n1, n2) = (&self.pool[e.node1], &self.pool[e.node2]);
                let (x3, y3, x4, y4) = (n1.x, n1.y, n2.x, n2.y);
                let denom = f64::from((y4 - y3) * (x2 - x1) - (x4 - x3) * (y2 - y1));
                if denom == 0.0 {
                    continue;
                }
                let ua = f64::from((x4 - x3) * (y1 - y3) - (y4 - y3) * (x1 - x3)) / denom;
                let ub = f64::from((x2 - x1) * (y1 - y3) - (y2 - y1) * (x1 - x3)) / denom;
                if dot(&e.normal, mv) >= 0.0
                    || !((0.0..=1.0).contains(&ua) && (0.0..=1.0).contains(&ub))
                {
                    continue;
                }
                if !(0.01..=0.99).contains(&ub) {
                    let node = if ub < 0.01 { e.node1 } else { e.node2 };
                    match self.leaves_node(node, mv) {
                        // `break` leaves this obstacle's edges only
                        Some(false) => {
                            closest_edge = Some(id);
                            node_at_xy = Some(node);
                            break;
                        }
                        Some(true) => continue,
                        None => {}
                    }
                }
                let x = (f64::from(x1) + ua * f64::from(x2 - x1)) as f32;
                let y = (f64::from(y1) + ua * f64::from(y2 - y1)) as f32;
                let (dx, dy) = (f64::from(x - x1), f64::from(y - y1));
                // IsoUtils.DistanceToSquared answers a float
                let dist_sq = f64::from((dx * dx + dy * dy) as f32);
                if dist_sq < closest {
                    closest = dist_sq;
                    closest_edge = Some(id);
                }
            }
        }
        (closest_edge, node_at_xy)
    }

    /// `edge2` of resolveCollision: the last other edge at the node that is not `edge1` again
    fn other_edge(&self, node: usize, edge1: usize) -> Option<usize> {
        let e1 = &self.edges[edge1];
        let at = |n: usize| (self.pool[n].x, self.pool[n].y);
        let (a, b) = (at(e1.node1), at(e1.node2));
        let mut edge2 = None;
        for &id in &self.pool[node].edges {
            let e = &self.edges[id];
            let (c, d) = (at(e.node1), at(e.node2));
            if self.shown(id)
                && id != edge1
                && (a != c || b != d)
                && (a != d || b != c)
                && (!e1.has_node(e.node1) || !e1.has_node(e.node2))
            {
                edge2 = Some(id);
            }
        }
        edge2
    }

    /// CCObjectOutline.trace
    fn trace(&mut self, x: i32, y: i32) {
        self.trace_nodes.clear();
        let node1 = self.node(x as f32 - 0.3, y as f32 - 0.3);
        self.trace_nodes.push(node1);
        self.trace_nw_n((x, y), None);
        let last = self.trace_nodes[self.trace_nodes.len() - 1];
        let at = |n: usize| (self.pool[n].x, self.pool[n].y);
        if self.trace_nodes.len() != 2 && at(node1) == at(last) {
            let i = self.trace_nodes.len() - 1;
            self.trace_nodes[i] = node1;
        } else {
            self.trace_nodes.clear();
        }
    }

    /// The first lines of every trace_*: the node moves, or a new one is made.
    fn extend(&mut self, extend: Option<usize>, x: f32, y: f32) {
        match extend {
            Some(n) => {
                self.pool[n].x = x;
                self.pool[n].y = y;
            }
            None => {
                let n = self.node(x, y);
                self.trace_nodes.push(n);
            }
        }
    }
    fn last(&self) -> Option<usize> {
        self.trace_nodes.last().copied()
    }
    fn at(&mut self, (x, y): (i32, i32)) -> &mut Outline {
        &mut self.oo[x as usize][y as usize]
    }

    /// CCObjectOutline.trace_NW_N
    fn trace_nw_n(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 + 0.3, p.1 as f32 - 0.3);
        let f = self.at(p);
        f.nw_n = false;
        if f.nw_e {
            self.trace_nw_e(p, None);
        } else if f.n_n {
            let l = self.last();
            self.trace_n_n(p, l);
        }
    }

    /// CCObjectOutline.trace_NW_S
    fn trace_nw_s(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 - 0.3, p.1 as f32 + 0.3);
        let f = self.at(p);
        f.nw_s = false;
        if f.nw_w {
            self.trace_nw_w(p, None);
        } else if let Some(f1) = outline(&mut self.oo, p.0 - 1, p.1) {
            if f1.n_s {
                let l = self.last();
                self.trace_n_s((p.0 - 1, p.1), l);
            }
        }
    }

    /// CCObjectOutline.trace_NW_W
    fn trace_nw_w(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 - 0.3, p.1 as f32 - 0.3);
        let f = self.at(p);
        f.nw_w = false;
        if f.nw_n {
            self.trace_nw_n(p, None);
        } else if let Some(f1) = outline(&mut self.oo, p.0, p.1 - 1) {
            if f1.w_w {
                let l = self.last();
                self.trace_w_w((p.0, p.1 - 1), l);
            }
        }
    }

    /// CCObjectOutline.trace_NW_E
    fn trace_nw_e(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 + 0.3, p.1 as f32 + 0.3);
        let f = self.at(p);
        f.nw_e = false;
        if f.nw_s {
            self.trace_nw_s(p, None);
        } else if f.w_e {
            let l = self.last();
            self.trace_w_e(p, l);
        }
    }

    /// CCObjectOutline.trace_W_E
    fn trace_w_e(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 + 0.3, (p.1 + 1) as f32 - 0.3);
        self.at(p).w_e = false;
        let below = (p.0, p.1 + 1);
        let Some(f1) = outline(&mut self.oo, below.0, below.1).map(|f| *f) else {
            return;
        };
        if f1.nw && f1.nw_e {
            let l = self.last();
            self.trace_nw_e(below, l);
        } else if f1.n_n {
            self.trace_n_n(below, None);
        }
    }

    /// CCObjectOutline.trace_W_W
    fn trace_w_w(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 - 0.3, p.1 as f32 + 0.3);
        let f = self.at(p);
        f.w_w = false;
        if f.nw_w {
            let l = self.last();
            self.trace_nw_w(p, l);
        } else if outline(&mut self.oo, p.0 - 1, p.1).is_some_and(|f| f.n_s) {
            self.trace_n_s((p.0 - 1, p.1), None);
        }
    }

    /// CCObjectOutline.trace_N_N
    fn trace_n_n(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, (p.0 + 1) as f32 - 0.3, p.1 as f32 - 0.3);
        self.at(p).n_n = false;
        let Some(f1) = outline(&mut self.oo, p.0 + 1, p.1).map(|f| *f) else {
            return;
        };
        if f1.nw_n {
            let l = self.last();
            self.trace_nw_n((p.0 + 1, p.1), l);
        } else if outline(&mut self.oo, p.0 + 1, p.1 - 1).is_some_and(|f| f.w_w) {
            self.trace_w_w((p.0 + 1, p.1 - 1), None);
        }
    }

    /// CCObjectOutline.trace_N_S
    fn trace_n_s(&mut self, p: (i32, i32), extend: Option<usize>) {
        self.extend(extend, p.0 as f32 + 0.3, p.1 as f32 + 0.3);
        let f = self.at(p);
        f.n_s = false;
        if f.nw_s {
            let l = self.last();
            self.trace_nw_s(p, l);
        } else if f.w_e {
            self.trace_w_e(p, None);
        }
    }
}

/// zombie.iso.Vector2.dot
fn dot(a: &Vector2, b: &Vector2) -> f32 {
    a.x * b.x + a.y * b.y
}

/// `normal.set(dx, dy); normal.normalize(); normal.rotate((float) Math.toRadians(90.0))`
fn normal_of(dx: f32, dy: f32) -> Vector2 {
    let mut n = Vector2::new(dx, dy);
    n.normalize();
    n.rotate(90.0f64.to_radians() as f32);
    n
}

/// zombie.pathfind.CollideWithObstacles.resolveCollision(IsoGameCharacter, nx, ny, finalPos): where a character at
/// `from` that wants to reach (nx, ny) may go. `has_stairs`: its square has stairs.
pub fn resolve_collision(
    g: &dyn GetSquare,
    vehicles: &[CollidingVehicle],
    from: (f32, f32, f32),
    has_stairs: bool,
    (nx, ny): (f32, f32),
) -> (f32, f32) {
    let (x1, y1, z1) = from;
    if has_stairs || (x1 == nx && y1 == ny) {
        return (nx, ny);
    }
    let mut mv = Vector2::new(nx - x1, ny - y1);
    mv.normalize();
    let mut c = Collider::default();
    let bounds = (x1.min(nx), y1.min(ny), x1.max(nx), y1.max(ny));
    let chr = (fastfloor(x1), fastfloor(y1));
    c.get_obstacles_in_rect(g, vehicles, bounds, chr, fastfloor(z1));
    c.check_edge_intersection();
    c.check_nodes_in_obstacles();
    c.calculate_node_visibility();
    c.resolve((x1, y1), (nx, ny), &mv)
}

/// zombie.pathfind.CollideWithObstacles.resolveCollision(IsoGameCharacter, radius, finalPos): where a character at `from`
/// goes to be `radius` away from the obstacle it is in; None when it does not collide. `mv`: the field `move`, which the
/// original leaves as the last step tested with the other overload set it, whoever made that step.
pub fn resolve_collision_radius(
    g: &dyn GetSquare,
    vehicles: &[CollidingVehicle],
    from: (f32, f32, f32),
    has_stairs: bool,
    radius: f32,
    mv: &Vector2,
) -> Option<(f32, f32)> {
    let (x1, y1, z1) = from;
    if has_stairs || radius <= 0.0 {
        return None;
    }
    let mut c = Collider::default();
    let bounds = (x1 - radius, y1 - radius, x1 + radius, y1 + radius);
    let chr = (fastfloor(x1), fastfloor(y1));
    c.get_obstacles_in_rect(g, vehicles, bounds, chr, fastfloor(z1));
    c.check_edge_intersection();
    c.check_nodes_in_obstacles();
    c.calculate_node_visibility();
    c.resolve_radius((x1, y1), radius, mv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::iso::iso_grid_square::IsoGridSquare;

    struct Empty;
    impl GetSquare for Empty {
        fn get_grid_square(&self, _: i32, _: i32, _: i32) -> Option<&IsoGridSquare> {
            None
        }
    }

    fn vehicle() -> CollidingVehicle {
        // the corner order VehiclePoly.init leaves: the normals point out
        let at = |x, y| Vector2::new(x, y);
        let poly = [
            at(20.0, 20.0),
            at(20.0, 24.0),
            at(22.0, 24.0),
            at(22.0, 20.0),
        ];
        let mut sum = 0.0;
        for i in 0..4 {
            let (a, b) = (poly[i], poly[(i + 1) % 4]);
            sum += (b.x - a.x) * (b.y + a.y);
        }
        assert!(sum >= 0.0);
        CollidingVehicle {
            chunk: (2, 2),
            square: (21, 22, 0),
            z: 0.0,
            poly,
            plus_radius: poly,
            shadow: poly,
        }
    }

    #[test]
    fn a_circle_reaches_a_vehicle_from_its_side_and_its_corner() {
        let v = vehicle();
        assert!(v.touches(21.0, 22.0, 0.3), "under it");
        assert!(v.touches(19.8, 22.0, 0.3) && !v.touches(19.6, 22.0, 0.3));
        // 0.2 from both sides is 0.283 from the corner, 0.25 is 0.354
        assert!(v.touches(19.8, 19.8, 0.3) && !v.touches(19.75, 19.75, 0.3));
    }

    #[test]
    fn a_step_into_a_vehicle_stops_at_its_side_and_slides() {
        let v = [vehicle()];
        let at =
            |from: (f32, f32), to| resolve_collision(&Empty, &v, (from.0, from.1, 0.0), false, to);
        // straight in, and obliquely: only the part along the side is left
        let (x, y) = at((19.95, 22.0), (20.05, 22.0));
        assert!(
            (x - 20.0).abs() < 1.0e-4 && (y - 22.0).abs() < 1.0e-4,
            "{x} {y}"
        );
        let (x, y) = at((19.95, 22.0), (20.05, 22.1));
        assert!(
            (x - 20.0).abs() < 1.0e-4 && (y - 22.1).abs() < 1.0e-4,
            "{x} {y}"
        );
        // away from it, or on another floor, nothing changes
        assert_eq!(at((19.95, 22.0), (19.85, 22.0)), (19.85, 22.0));
        let up = resolve_collision(&Empty, &v, (19.95, 22.0, 1.0), false, (20.05, 22.0));
        assert_eq!(up, (20.05, 22.0));
    }
}
