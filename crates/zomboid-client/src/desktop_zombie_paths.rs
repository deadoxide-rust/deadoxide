//! Resident PolygonalMap2 PMThread. The simulation publishes collision tasks
//! and consumes answers; only the worker owns the expensive search/cache.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use zomboid_engine::zombie::{
    characters::iso_zombie::IsoZombie,
    pathfind::{
        path::{Mover, PathFindRequest},
        path_map::{BitsContext, ChunkUpdateTask},
        polygonal_map2::PolygonalMap2,
    },
};
use zomboid_scene::scene::Scene;

const MAX_PENDING: usize = 256;
// zombie.pathfind.Sync: fps=20, period=50_000_000 nanoseconds.
const PERIOD: Duration = Duration::from_millis(50);
type Tasks = HashMap<(i32, i32), Arc<ChunkUpdateTask>>;

#[derive(Clone, Copy, Debug, Default)]
pub struct PathServiceMetrics {
    pub topology_revision: u64,
    pub topology_updates: u64,
    pub queued: usize,
    pub in_flight: usize,
    pub completed: u64,
    pub submitted: u64,
    pub cancelled: u64,
    pub stale_results: u64,
    pub deferred: u64,
    pub topology_scan_last_ms: f64,
    pub topology_scan_max_ms: f64,
    pub worker_last_ms: f64,
    pub worker_max_ms: f64,
}

#[derive(Default)]
struct Mailbox {
    stop: bool,
    topology: Option<Arc<Tasks>>,
    aggro: VecDeque<PathFindRequest>,
    other: VecDeque<PathFindRequest>,
    // Includes queued, currently searching and completed-but-undelivered IDs.
    active: HashSet<u64>,
    answers: VecDeque<PathFindRequest>,
    metrics: PathServiceMetrics,
}

impl Mailbox {
    fn publish(&mut self, revision: u64, tasks: Arc<Tasks>) {
        self.topology = Some(tasks);
        self.metrics.topology_revision = revision;
        self.metrics.topology_updates += 1;
    }

    fn cancel_missing(&mut self, routes: &HashMap<u64, usize>) {
        let before = self.active.len();
        self.active.retain(|id| routes.contains_key(id));
        self.metrics.cancelled += (before - self.active.len()) as u64;
        self.aggro.retain(|r| self.active.contains(&r.id));
        self.other.retain(|r| self.active.contains(&r.id));
        self.answers.retain(|r| self.active.contains(&r.id));
    }

    fn enqueue(&mut self, request: PathFindRequest) {
        debug_assert!(self.active.len() < MAX_PENDING);
        self.active.insert(request.id);
        self.metrics.submitted += 1;
        if matches!(
            request.mover,
            Mover::Zombie {
                has_target: true,
                ..
            }
        ) {
            self.aggro.push_back(request);
        } else {
            self.other.push_back(request);
        }
    }

    fn pop(&mut self) -> Option<PathFindRequest> {
        self.aggro.pop_front().or_else(|| self.other.pop_front())
    }

    fn metrics(&self) -> PathServiceMetrics {
        PathServiceMetrics {
            queued: self.aggro.len() + self.other.len(),
            ..self.metrics
        }
    }
}

type Shared = Arc<(Mutex<Mailbox>, Condvar)>;

fn run_worker(shared: Shared, bounds: (i32, i32, i32, i32)) {
    let (lock, wake) = &*shared;
    let mut map = PolygonalMap2::new(bounds.0, bounds.1, bounds.2, bounds.3);
    let mut installed = Arc::new(Tasks::new());
    let mut next_update = Instant::now();
    loop {
        let (topology, requests) = {
            let Ok(mut m) = lock.lock() else {
                return;
            };
            loop {
                if m.stop {
                    return;
                }
                let work = m.topology.is_some() || !m.aggro.is_empty() || !m.other.is_empty();
                if work {
                    let remaining = next_update.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let Ok((guard, _)) = wake.wait_timeout(m, remaining) else {
                        return;
                    };
                    m = guard;
                } else {
                    let Ok(guard) = wake.wait(m) else {
                        return;
                    };
                    m = guard;
                }
            }
            let topology = m.topology.take();
            // PolygonalMap2.updateThread: at most two uncancelled requests.
            let requests: Vec<_> = (0..2).filter_map(|_| m.pop()).collect();
            m.metrics.in_flight = requests.len();
            (topology, requests)
        };
        let start = Instant::now();
        let _t = zomboid_engine::perf::span("zombie paths");
        if let Some(topology) = topology {
            map.map.chunks.retain(|key, _| topology.contains_key(key));
            for (key, task) in topology.iter() {
                if !installed.get(key).is_some_and(|old| Arc::ptr_eq(old, task)) {
                    map.map.execute_chunk_update(task);
                }
            }
            installed = topology;
            map.mark_rebuild();
        }
        for request in requests {
            // Retargeting and eviction can cancel work while
            // a previous request searches. Never hold the mailbox during A*.
            {
                let Ok(m) = lock.lock() else {
                    return;
                };
                if m.stop {
                    return;
                }
                if !m.active.contains(&request.id) {
                    continue;
                }
            }
            map.add_request(
                request.mover,
                request.start_x,
                request.start_y,
                request.start_z,
                request.target_x,
                request.target_y,
                request.target_z,
                &request.target_xyz,
            );
            map.update_thread();
            let mut answers = map.update_main();
            let Ok(mut m) = lock.lock() else {
                return;
            };
            if !m.active.contains(&request.id) {
                m.metrics.stale_results += answers.len() as u64;
                continue;
            }
            for mut answer in answers.drain(..) {
                // PolygonalMap2 owns its local queue IDs; the host ID belongs
                // to a single actor admission and survives worker rebuilds.
                answer.id = request.id;
                m.answers.push_back(answer);
                m.metrics.completed += 1;
            }
        }
        let Ok(mut m) = lock.lock() else {
            return;
        };
        m.metrics.in_flight = 0;
        m.metrics.worker_last_ms = start.elapsed().as_secs_f64() * 1000.0;
        m.metrics.worker_max_ms = m.metrics.worker_max_ms.max(m.metrics.worker_last_ms);
        wake.notify_all();
        next_update = start + PERIOD;
    }
}

pub struct ResidentZombiePaths {
    tasks: Arc<Tasks>,
    candidates: HashMap<(i32, i32), u64>,
    revision: u64,
    next_id: u64,
    routes: HashMap<u64, usize>,
    next_slot: usize,
    shared: Shared,
    worker: Option<JoinHandle<()>>,
}

impl ResidentZombiePaths {
    pub fn new(scene: &Scene) -> Result<Self, String> {
        let st = scene
            .state
            .as_ref()
            .ok_or("resident zombie paths need native scene")?;
        let meta = &st.world.meta_grid;
        let width = meta.max_x - meta.min_x + 1;
        let height = meta.max_y - meta.min_y + 1;
        if width <= 0 || height <= 0 {
            return Err("invalid native metagrid bounds".into());
        }
        let bounds = (meta.min_x, meta.min_y, width, height);
        let mut paths = Self {
            tasks: Arc::new(Tasks::new()),
            candidates: HashMap::new(),
            revision: 0,
            next_id: 1,
            routes: HashMap::new(),
            next_slot: 0,
            shared: Arc::new((Mutex::new(Mailbox::default()), Condvar::new())),
            worker: None,
        };
        paths.refresh(scene)?;
        let shared = Arc::clone(&paths.shared);
        paths.worker = Some(
            thread::Builder::new()
                .name("PMThread".into())
                .spawn(move || run_worker(shared, bounds))
                .map_err(|e| format!("start PMThread: {e}"))?,
        );
        Ok(paths)
    }

    /// Scene publication/rebuild revisions are conservative change candidates
    /// (including edited chunks and their halo). Only an exact changed native
    /// task (bits, costs, level bounds, slopes) advances topology generation.
    /// Requests and paths outlive it, as chunk tasks do in PolygonalMap2: chunks arrive all the time in a moving car.
    fn refresh(&mut self, scene: &Scene) -> Result<(), String> {
        let start = Instant::now();
        let st = scene
            .state
            .as_ref()
            .ok_or("resident zombie paths need native scene")?;
        let cx = BitsContext {
            sm: &st.world.sprites,
            alias: &st.world.alias,
        };
        let mut changes = Vec::new();
        for chunk in &st.chunks {
            let key = (chunk.wx, chunk.wy);
            let candidate = scene.fbo_chunk_revision(chunk.wx, chunk.wy);
            if self.candidates.get(&key) == Some(&candidate) && self.tasks.contains_key(&key) {
                continue;
            }
            self.candidates.insert(key, candidate);
            if !self
                .tasks
                .get(&key)
                .is_some_and(|old| old.matches_chunk(&cx, chunk))
            {
                changes.push((key, Arc::new(ChunkUpdateTask::init(&cx, chunk))));
            }
        }
        let changed =
            self.revision == 0 || self.tasks.len() != st.chunks.len() || !changes.is_empty();
        if changed {
            self.revision = self
                .revision
                .checked_add(1)
                .ok_or("path topology revision exhausted")?;
            let keys: HashSet<_> = st.chunks.iter().map(|c| (c.wx, c.wy)).collect();
            let tasks = Arc::make_mut(&mut self.tasks);
            tasks.retain(|key, _| keys.contains(key));
            self.candidates.retain(|key, _| keys.contains(key));
            tasks.extend(changes);
        }
        let (lock, wake) = &*self.shared;
        let mut m = lock.lock().map_err(|_| "PMThread mailbox poisoned")?;
        m.metrics.topology_scan_last_ms = start.elapsed().as_secs_f64() * 1000.0;
        m.metrics.topology_scan_max_ms = m
            .metrics
            .topology_scan_max_ms
            .max(m.metrics.topology_scan_last_ms);
        if changed {
            m.publish(self.revision, Arc::clone(&self.tasks));
            wake.notify_one();
        }
        Ok(())
    }

    /// One main-thread pump per simulation tick. Never runs the A* search.
    pub fn service(
        &mut self,
        scene: &Scene,
        actors: &mut [Option<IsoZombie>],
    ) -> Result<(), String> {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            return Err("PMThread stopped unexpectedly".into());
        }
        self.refresh(scene)?;
        self.routes.retain(|id, slot| {
            actors
                .get(*slot)
                .and_then(Option::as_ref)
                .is_some_and(|actor| actor.path.live_request_id() == Some(*id))
        });
        let (lock, wake) = &*self.shared;
        let mut m = lock.lock().map_err(|_| "PMThread mailbox poisoned")?;
        m.cancel_missing(&self.routes);
        while let Some(answer) = m.answers.pop_front() {
            m.active.remove(&answer.id);
            if let Some(slot) = self.routes.remove(&answer.id) {
                if actors
                    .get_mut(slot)
                    .and_then(Option::as_mut)
                    .is_some_and(|actor| actor.accept_live_path_result(&answer))
                {
                    continue;
                }
            }
            m.metrics.stale_results += 1;
        }
        // Rotate admission across actor slots when capacity is exhausted.
        // Worker ordering within admitted requests retains Java's aggro priority.
        let len = actors.len();
        let start = self.next_slot % len.max(1);
        let mut first_deferred = None;
        for offset in 0..len {
            let slot = (start + offset) % len;
            let Some(actor) = actors[slot].as_mut() else {
                continue;
            };
            actor.path.clear_live_cancellations();
            // A detached actor may return with a previously cancelled ID.
            // Reissue it from its real position instead of waiting forever.
            if actor
                .path
                .live_request_id()
                .is_some_and(|id| self.routes.get(&id) != Some(&slot))
            {
                let p = &actor.character.moving;
                actor.path.invalidate_live_route((p.x, p.y, p.z));
                actor.path.clear_live_cancellations();
            }
            if !actor.path.wants_live_request() {
                continue;
            }
            if m.active.len() >= MAX_PENDING {
                m.metrics.deferred += 1;
                first_deferred.get_or_insert(slot);
                continue;
            }
            let id = self.next_id;
            self.next_id = self
                .next_id
                .checked_add(1)
                .ok_or("path request ID exhausted")?;
            let mover = Mover::Zombie {
                crawling: actor.crawling,
                can_crawl_under_vehicle: actor.can_crawl_under_vehicle,
                can_walk: !actor.crawling,
                has_target: actor.sp.target,
            };
            if let Some(request) = actor.path.begin_live_request(id, mover) {
                self.routes.insert(id, slot);
                m.enqueue(request);
            }
        }
        self.next_slot = first_deferred.unwrap_or(0);
        drop(m);
        wake.notify_one();
        Ok(())
    }

    pub fn metrics(&self) -> PathServiceMetrics {
        self.shared
            .0
            .lock()
            .map(|m| m.metrics())
            .unwrap_or_default()
    }
}

impl Drop for ResidentZombiePaths {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        if let Ok(mut m) = lock.lock() {
            m.stop = true;
        }
        wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::zombie::pathfind::{
        path_find_behavior2::{PathFindBehavior2, PathFindProgress},
        path_map::{UpdateLevel, BIT_SOLID, BIT_SOLID_FLOOR},
    };

    fn request(id: u64, aggro: bool) -> PathFindRequest {
        PathFindRequest::init(
            id,
            Mover::Zombie {
                crawling: false,
                can_crawl_under_vehicle: false,
                can_walk: true,
                has_target: aggro,
            },
            1.5,
            3.5,
            0.0,
            6.5,
            3.5,
            0.0,
        )
    }

    #[test]
    fn mailbox_cancels_retargeted_slots_and_keeps_requests_over_new_topology() {
        let mut m = Mailbox::default();
        m.publish(1, Arc::new(Tasks::new()));
        m.enqueue(request(1, false));
        m.enqueue(request(2, true));
        m.enqueue(request(3, true));
        assert_eq!(m.pop().expect("aggro priority").id, 2);
        m.cancel_missing(&HashMap::from([(1, 0), (3, 2)]));
        assert!(!m.active.contains(&2));
        assert_eq!(m.pop().expect("remaining aggro").id, 3);
        assert_eq!(m.pop().expect("ordinary request").id, 1);
        m.answers.push_back(request(1, false));
        m.publish(2, Arc::new(Tasks::new()));
        assert!(m.active.contains(&1) && m.active.contains(&3));
        assert_eq!(m.answers.len(), 1);
        assert_eq!(m.metrics.cancelled, 1);
        assert_eq!(m.metrics.topology_revision, 2);
        assert_eq!(m.metrics.topology_updates, 2);
    }

    #[test]
    fn async_requests_keep_the_actor_id_and_search_around_real_collision_bits() {
        let mut bits = vec![BIT_SOLID_FLOOR; 64];
        bits[3 + 3 * 8] |= BIT_SOLID;
        bits[3 + 4 * 8] |= BIT_SOLID;
        let topology = Arc::new(HashMap::from([(
            (0, 0),
            Arc::new(ChunkUpdateTask {
                wx: 0,
                wy: 0,
                min_level: 32,
                max_level: 32,
                levels: vec![UpdateLevel {
                    data: bits,
                    cost: vec![0; 64],
                    sloped: Vec::new(),
                }],
            }),
        )]));
        let shared = Arc::new((Mutex::new(Mailbox::default()), Condvar::new()));
        let mut behavior = PathFindBehavior2::default();
        behavior.live_enabled = true;
        behavior.path_to_character((1.5, 3.5, 0.0), [6.5, 3.5, 0.0]);
        behavior.finder_progress = PathFindProgress::NotYetFound;
        let job = behavior
            .begin_live_request(9876, request(0, true).mover)
            .expect("request");
        {
            let mut m = shared.0.lock().expect("mailbox");
            m.publish(1, topology);
            m.enqueue(job);
        }
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || run_worker(worker_shared, (0, 0, 1, 1)));
        let m = shared.0.lock().expect("mailbox");
        let (mut m, _) = shared
            .1
            .wait_timeout_while(m, Duration::from_secs(5), |m| m.answers.is_empty())
            .expect("worker completion");
        let answer = m.answers.pop_front();
        m.stop = true;
        drop(m);
        shared.1.notify_one();
        worker.join().expect("worker exit");
        let answer = answer.expect("PMThread result");
        assert_eq!(answer.id, 9876);
        assert!(behavior.accept_live_result(&answer));
        assert_eq!(behavior.finder_progress, PathFindProgress::Found);
        assert!(behavior.live_path.nodes.len() > 2);
        assert!(behavior.live_path.length() > 5.0);
        behavior.path_to_character((1.5, 3.5, 0.0), [6.5, 2.5, 0.0]);
        behavior.finder_progress = PathFindProgress::NotYetFound;
        assert!(behavior
            .begin_live_request(9877, request(0, true).mover)
            .is_some());
        assert!(!behavior.accept_live_result(&answer));
        assert_eq!(behavior.live_request_id(), Some(9877));
    }
}
