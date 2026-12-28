//! zombie.pathfind.PathFindBehavior2: headless pending requests and the opt-in
//! live single-player path queue. The original Java PolygonalMap2 search is
//! serviced by the host; ordinary flat path following lives in PathFindState.
//! Headless requests deliberately never complete (oracle zombieai).

use super::{
    path::{Mover, Path, PathFindRequest, PathNode},
    polygonal_map2::PolygonalMap2,
};

/// zombie.pathfind.PathFindBehavior2.Goal
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goal {
    #[default]
    None,
    Character,
    Location,
    Sound,
}

impl Goal {
    /// `Enum.name()`
    pub fn name(self) -> &'static str {
        match self {
            Goal::None => "None",
            Goal::Character => "Character",
            Goal::Location => "Location",
            Goal::Sound => "Sound",
        }
    }
}

/// zombie.ai.astar.AStarPathFinder.PathFindProgress (`chr.getFinder().progress`, kept here with the behaviour).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathFindProgress {
    #[default]
    NotRunning,
    NotYetFound,
    Failed,
    Found,
}

/// zombie.pathfind.PathFindBehavior2.BehaviorResult
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorResult {
    Working,
    Failed,
    Succeeded,
}

/// zombie.pathfind.PathFindBehavior2, the fields `pathToLocation`/`setData` write (field initialisers: `isCancel`
/// true, goal `None`).
#[derive(Clone, Debug, PartialEq)]
pub struct PathFindBehavior2 {
    /// Live opt-in: the headless oracle never receives completed requests.
    pub live_enabled: bool,
    pub live_ticks: u64,
    pub live_ignore_offset_since: u64,
    pub live_last_seen: Option<[i32; 3]>,
    pub live_path: Path,
    pub live_path_attached: bool,
    pub live_next: Option<[f32; 2]>,
    pub(crate) live_request: Option<u64>,
    pub(crate) live_cancelled: Vec<u64>,
    pub is_cancel: bool,
    pub started_moving: bool,
    pub goal: Goal,
    pub start_x: f32,
    pub start_y: f32,
    pub start_z: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub target_z: f32,
    pub path_index: i32,
    pub stopping: bool,
    /// `chr.getFinder().progress`
    pub finder_progress: PathFindProgress,
    /// `pathNextIsSet` (false until a found path sets its next point)
    pub path_next_is_set: bool,
    /// `walkingOnTheSpot`
    pub walking_on_the_spot: crate::zombie::ai::walking_on_the_spot::WalkingOnTheSpot,
}

impl Default for PathFindBehavior2 {
    fn default() -> Self {
        PathFindBehavior2 {
            live_enabled: false,
            live_ticks: 0,
            live_ignore_offset_since: 0,
            live_last_seen: None,
            live_path: Path::default(),
            live_path_attached: false,
            live_next: None,
            live_request: None,
            live_cancelled: Vec::new(),
            is_cancel: true,
            started_moving: false,
            goal: Goal::None,
            start_x: 0.0,
            start_y: 0.0,
            start_z: 0.0,
            target_x: 0.0,
            target_y: 0.0,
            target_z: 0.0,
            path_index: 0,
            stopping: false,
            finder_progress: PathFindProgress::NotRunning,
            path_next_is_set: false,
            walking_on_the_spot: Default::default(),
        }
    }
}

impl PathFindBehavior2 {
    /// zombie.pathfind.PathFindBehavior2.pathToLocation(int, int, int) for a character at (`chr_x`, `chr_y`,
    /// `chr_z`). `setData` also cancels the request in the polygonal map and sets the character's finder progress
    /// to `notrunning`: neither is modelled.
    pub fn path_to_location(&mut self, chr: (f32, f32, f32), x: i32, y: i32, z: i32) {
        self.is_cancel = false;
        self.started_moving = false;
        self.goal = Goal::Location;
        self.set_data(chr, x as f32 + 0.5, y as f32 + 0.5, z as f32);
    }

    /// zombie.pathfind.PathFindBehavior2.pathToSound(int,int,int).
    pub fn path_to_sound(&mut self, chr: (f32, f32, f32), x: i32, y: i32, z: i32) {
        self.is_cancel = false;
        self.started_moving = false;
        self.goal = Goal::Sound;
        self.set_data(chr, x as f32 + 0.5, y as f32 + 0.5, z as f32);
    }

    /// PathFindBehavior2.pathToCharacter: ordinary standing non-vehicle target.
    pub fn path_to_character(&mut self, chr: (f32, f32, f32), target: [f32; 3]) {
        self.is_cancel = false;
        self.started_moving = false;
        self.goal = Goal::Character;
        self.set_data(chr, target[0], target[1], target[2]);
    }

    pub fn is_target_location(&self, x: f32, y: f32, z: f32) -> bool {
        self.goal == Goal::Location
            && self.target_x == x
            && self.target_y == y
            && self.target_z.floor() == z.floor()
    }

    /// The host services all actors against one resident map, then runs the
    /// original PolygonalMap2.updateThread queue and delivers updateMain.
    /// A path request is submitted only after the state has asked for one.
    pub fn service_live_request(&mut self, map: &mut PolygonalMap2, mover: Mover) {
        for id in self.live_cancelled.drain(..) {
            map.cancel_request(id);
        }
        if self.live_enabled
            && self.finder_progress == PathFindProgress::NotYetFound
            && self.live_request.is_none()
        {
            self.live_request = Some(map.add_request(
                mover,
                self.start_x,
                self.start_y,
                self.start_z,
                self.target_x,
                self.target_y,
                self.target_z,
                &[],
            ));
        }
    }

    /// Main-thread half of PolygonalMap2.addRequest for the resident PMThread.
    /// The host allocates globally unique IDs only when its bounded queue has room.
    pub fn begin_live_request(&mut self, id: u64, mover: Mover) -> Option<PathFindRequest> {
        if !self.live_enabled
            || self.finder_progress != PathFindProgress::NotYetFound
            || self.live_request.is_some()
        {
            return None;
        }
        self.live_request = Some(id);
        Some(PathFindRequest::init(
            id,
            mover,
            self.start_x,
            self.start_y,
            self.start_z,
            self.target_x,
            self.target_y,
            self.target_z,
        ))
    }

    pub fn live_request_id(&self) -> Option<u64> {
        self.live_request
    }

    pub fn wants_live_request(&self) -> bool {
        self.live_enabled
            && self.finder_progress == PathFindProgress::NotYetFound
            && self.live_request.is_none()
    }

    /// Retire cancelled IDs after the host has reconciled the current ID for
    /// every actor. The synchronous oracle still drains them through its map.
    pub fn clear_live_cancellations(&mut self) {
        self.live_cancelled.clear();
    }

    /// Accept only the still-current request, never an earlier target's path.
    /// The bounded follower admits non-crawl path nodes.
    pub fn accept_live_result(&mut self, result: &PathFindRequest) -> bool {
        if self.live_request != Some(result.id) {
            return false;
        }
        self.live_request = None;
        self.live_path.clear();
        if result.cancel
            || result.path.nodes.len() < 2
            || result
                .path
                .nodes
                .iter()
                .any(|n| n.flags != 0 || !n.x.is_finite() || !n.y.is_finite() || !n.z.is_finite())
        {
            self.finder_progress = PathFindProgress::Failed;
        } else {
            self.live_path.copy_from(&result.path);
            self.finder_progress = PathFindProgress::Found;
            self.path_index = 0;
        }
        true
    }

    /// zombie.pathfind.PathFindBehavior2.closestPointOnPath: the segment (with a node on the mover's level) nearest to
    /// (x, y, z), and how far along it. `permits` is the original's ghost-collision test of an adjacent projected square;
    /// `apparent_z` is `PolygonalMap2.getApparentZ` of a node's square (the node's own z without one).
    pub fn closest_live_segment(
        &self,
        (x, y, z): (f32, f32, f32),
        mut permits: impl FnMut(f64, f64) -> bool,
        apparent_z: impl Fn(&PathNode) -> f32,
    ) -> Option<(usize, f32)> {
        let floor = |v: f32| v.floor() as i32;
        let mut closest = f32::MAX;
        let mut result = None;
        for (i, segment) in self.live_path.nodes.windows(2).enumerate() {
            let (a, b) = (&segment[0], &segment[1]);
            if floor(a.z) != floor(z) && floor(b.z) != floor(z) {
                continue;
            }
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            // a float numerator over a double denominator; NaN for two nodes at one place, which no comparison takes
            let mut u = f64::from((x - a.x) * dx + (y - a.y) * dy)
                / (f64::from(dx).powi(2) + f64::from(dy).powi(2));
            let mut px = f64::from(a.x) + u * f64::from(dx);
            let mut py = f64::from(a.y) + u * f64::from(dy);
            if u <= 0.0 {
                (px, py, u) = (f64::from(a.x), f64::from(a.y), 0.0);
            } else if u >= 1.0 {
                (px, py, u) = (f64::from(b.x), f64::from(b.y), 1.0);
            }
            if !permits(px, py) {
                continue;
            }
            let near = (px.floor() as i32 - floor(x)).abs() <= 1
                && (py.floor() as i32 - floor(y)).abs() <= 1;
            let closest_z = if near {
                let (z1, z2) = (apparent_z(a), apparent_z(b));
                z1 + (z2 - z1) * u as f32
            } else {
                z
            };
            // IsoUtils.DistanceToSquared
            let (ex, ey, ez) = (x - px as f32, y - py as f32, z - closest_z);
            let d = ex * ex + ey * ey + ez * ez;
            if d < closest {
                closest = d;
                result = Some((i, u as f32));
            }
        }
        result
    }

    /// A detached actor that returns with a cancelled request restarts at its
    /// actual position, not the stale request origin.
    pub fn invalidate_live_route(&mut self, chr: (f32, f32, f32)) {
        if !self.live_enabled || self.finder_progress == PathFindProgress::NotRunning {
            return;
        }
        self.cancel_live_request();
        self.live_path.clear();
        self.live_next = None;
        self.path_next_is_set = false;
        self.live_path_attached = false;
        self.start_x = chr.0;
        self.start_y = chr.1;
        self.start_z = chr.2;
        self.path_index = 0;
        self.started_moving = false;
        self.stopping = false;
        self.finder_progress = PathFindProgress::NotRunning;
    }

    fn cancel_live_request(&mut self) {
        if let Some(id) = self.live_request.take() {
            self.live_cancelled.push(id);
        }
    }

    /// zombie.pathfind.PathFindBehavior2.pathToLocationF(float, float, float)
    pub fn path_to_location_f(&mut self, chr: (f32, f32, f32), x: f32, y: f32, z: f32) {
        self.is_cancel = false;
        self.started_moving = false;
        self.goal = Goal::Location;
        self.set_data(chr, x, y, z);
    }

    /// `getTargetChar() != null`: the goal is a character
    pub fn has_target_character(&self) -> bool {
        self.goal == Goal::Character
    }

    /// zombie.pathfind.PathFindBehavior2.update(): the part before a path is found. A not-yet-running request is queued
    /// at the polygonal map (`addRequest`, not modelled: it never completes headless) and the progress becomes
    /// `notyetfound`; a pending one keeps the behaviour `Working`. `Err` for the branches that need a found path.
    pub fn update(&mut self) -> Result<BehaviorResult, String> {
        match self.finder_progress {
            PathFindProgress::NotRunning => {
                self.finder_progress = PathFindProgress::NotYetFound;
                // walkingOnTheSpot.reset(x, y): only read once a path is found
                self.update_while_running_pathfind()?;
                Ok(BehaviorResult::Working)
            }
            PathFindProgress::NotYetFound => {
                self.update_while_running_pathfind()?;
                Ok(BehaviorResult::Working)
            }
            PathFindProgress::Failed => Ok(BehaviorResult::Failed),
            PathFindProgress::Found => Err(
                "PathFindBehavior2.update: walking a found path is not ported (the request never completes headless)"
                    .into(),
            ),
        }
    }

    /// zombie.pathfind.PathFindBehavior2.updateWhileRunningPathfind: `moveToPoint` only once a next point is set.
    fn update_while_running_pathfind(&self) -> Result<(), String> {
        if self.path_next_is_set {
            return Err("PathFindBehavior2.moveToPoint is not ported".into());
        }
        Ok(())
    }

    /// zombie.pathfind.PathFindBehavior2.setData
    fn set_data(&mut self, chr: (f32, f32, f32), target_x: f32, target_y: f32, target_z: f32) {
        if self.live_enabled {
            self.cancel_live_request();
        }
        self.start_x = chr.0;
        self.start_y = chr.1;
        self.start_z = chr.2;
        self.target_x = target_x;
        self.target_y = target_y;
        self.target_z = target_z;
        self.path_index = 0;
        // PolygonalMap2.cancelRequest(chr); chr.getFinder().progress = notrunning
        self.finder_progress = PathFindProgress::NotRunning;
        self.stopping = false;
    }

    /// PathFindBehavior2.cancel's effect on the request (PathFindState.exit): `cancelRequest`, progress `notrunning`.
    pub fn cancel_request(&mut self) {
        if self.live_enabled {
            self.cancel_live_request();
            self.live_path_attached = false;
            self.live_path.clear();
            self.live_next = None;
            self.path_next_is_set = false;
        }
        self.finder_progress = PathFindProgress::NotRunning;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zombie::pathfind::path_map::{
        ChunkUpdateTask, UpdateLevel, BIT_SOLID, BIT_SOLID_FLOOR,
    };

    const MOVER: Mover = Mover::Zombie {
        crawling: false,
        can_crawl_under_vehicle: false,
        can_walk: true,
        has_target: true,
    };

    fn map_with_obstacle() -> PolygonalMap2 {
        let mut map = PolygonalMap2::new(0, 0, 1, 1);
        let mut bits = vec![BIT_SOLID_FLOOR; 64];
        // Actual path-map solid bits; direct segment from (1.5,3.5) to
        // (6.5,3.5) crosses this solid tile. Use the original VGA search.
        bits[3 + 3 * 8] |= BIT_SOLID;
        bits[3 + 4 * 8] |= BIT_SOLID;
        map.map.execute_chunk_update(&ChunkUpdateTask {
            wx: 0,
            wy: 0,
            min_level: 32,
            max_level: 32,
            levels: vec![UpdateLevel {
                data: bits,
                cost: vec![0; 64],
                sloped: Vec::new(),
            }],
        });
        map.mark_rebuild();
        map
    }

    #[test]
    fn live_polygonal_request_routes_around_solid_and_rejects_cancelled_target() {
        let mut map = map_with_obstacle();
        let mut b = PathFindBehavior2 {
            live_enabled: true,
            ..Default::default()
        };
        b.path_to_character((1.5, 3.5, 0.), [6.5, 3.5, 0.]);
        assert_eq!(b.goal, Goal::Character);
        assert_eq!((b.target_x, b.target_y, b.target_z), (6.5, 3.5, 0.));
        b.finder_progress = PathFindProgress::NotYetFound;
        b.service_live_request(&mut map, MOVER);
        let old = b.live_request.unwrap();
        b.path_to_character((1.5, 3.5, 0.), [6.5, 2.5, 0.]);
        b.finder_progress = PathFindProgress::NotYetFound;
        b.service_live_request(&mut map, MOVER);
        map.update_thread();
        for answer in map.update_main() {
            if answer.id == old {
                assert!(answer.cancel);
                assert!(!b.accept_live_result(&answer));
            } else {
                assert!(b.accept_live_result(&answer));
            }
        }
        // Now use the route that actually crosses the solid in a direct line.
        b.path_to_character((1.5, 3.5, 0.), [6.5, 3.5, 0.]);
        b.finder_progress = PathFindProgress::NotYetFound;
        b.service_live_request(&mut map, MOVER);
        map.update_thread();
        let answers = map.update_main();
        assert_eq!(answers.len(), 1);
        assert!(b.accept_live_result(&answers[0]));
        assert_eq!(b.finder_progress, PathFindProgress::Found);
        assert!(
            b.live_path.nodes.len() > 2,
            "path failed to detour: {:?}",
            b.live_path.nodes
        );
        assert!(b.live_path.nodes.iter().any(|n| (n.y - 3.5).abs() > 0.1));
        assert!(b.live_path.length() > 5.0);
        b.invalidate_live_route((2., 3., 0.));
        assert!(b.live_path.is_empty() && !b.live_path_attached);
        assert_eq!((b.start_x, b.start_y), (2., 3.));
        assert_eq!(b.finder_progress, PathFindProgress::NotRunning);
    }

    #[test]
    fn live_closest_projection_skips_blocked_segment_and_headless_stays_pending() {
        let mut b = PathFindBehavior2::default();
        b.path_to_location((1.5, 1.5, 0.), 4, 4, 0);
        assert!(b.is_target_location(4.5, 4.5, 0.));
        assert_eq!(b.update().unwrap(), BehaviorResult::Working);
        let mut map = map_with_obstacle();
        b.service_live_request(&mut map, MOVER);
        map.update_thread();
        assert!(map.update_main().is_empty());
        assert_eq!(b.finder_progress, PathFindProgress::NotYetFound);
        b.live_enabled = true;
        b.live_path.add_node(0., 0., 0., 0);
        b.live_path.add_node(4., 0., 0., 0);
        b.live_path.add_node(4., 4., 0., 0);
        assert_eq!(
            b.closest_live_segment((2., 1., 0.), |_, _| true, |n| n.z),
            Some((0, 0.5))
        );
        assert_eq!(
            b.closest_live_segment((2., 1., 0.), |_, py| py != 0., |n| n.z),
            Some((1, 0.25))
        );
    }
}
