//! Opt-in CPU frame phase measurements. The inter-redraw interval includes
//! scheduling/presentation delays; individual timings are not GPU timestamps.
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    time::Instant,
};

#[derive(Clone, Copy, Default)]
pub struct SimulationProfile {
    pub path_service_ms: f64,
    pub topology_scan_ms: f64,
    pub perception_ms: f64,
    pub zombie_update_ms: f64,
    pub contacts_ms: f64,
    pub combat_setup_ms: f64,
    pub combat_actor_admission_ms: f64,
    pub combat_marker_sync_ms: f64,
    pub combat_thump_ms: f64,
    pub player_preparation_ms: f64,
    pub player_controller_ms: f64,
    pub player_collision_ms: f64,
    pub player_attacks_ms: f64,
    pub actors: u64,
    pub los_queries: u64,
    pub los_hits: u64,
    pub shelter_queries: u64,
    pub shelter_hits: u64,
}
impl SimulationProfile {
    pub fn accumulate(&mut self, other: Self) {
        self.path_service_ms += other.path_service_ms;
        self.topology_scan_ms += other.topology_scan_ms;
        self.perception_ms += other.perception_ms;
        self.zombie_update_ms += other.zombie_update_ms;
        self.contacts_ms += other.contacts_ms;
        self.actors += other.actors;
        self.combat_setup_ms += other.combat_setup_ms;
        self.combat_actor_admission_ms += other.combat_actor_admission_ms;
        self.combat_marker_sync_ms += other.combat_marker_sync_ms;
        self.combat_thump_ms += other.combat_thump_ms;
        self.player_preparation_ms += other.player_preparation_ms;
        self.player_controller_ms += other.player_controller_ms;
        self.player_collision_ms += other.player_collision_ms;
        self.player_attacks_ms += other.player_attacks_ms;
        self.los_queries += other.los_queries;
        self.los_hits += other.los_hits;
        self.shelter_queries += other.shelter_queries;
        self.shelter_hits += other.shelter_hits;
    }
}
#[derive(Default)]
pub struct Frame {
    pub interval: f64,
    pub cpu: f64,
    pub sim: f64,
    pub ticks: u32,
    pub stream: f64,
    pub commits: u32,
    pub color: f64,
    pub depth: f64,
    pub acquire: f64,
    pub draw: f64,
    pub ui: f64,
    pub present: f64,
    pub gpu_wait: f64,
    pub pending: usize,
    pub color_patches: usize,
    pub color_bytes: usize,
    pub submitted: bool,
    pub x: f32,
    pub y: f32,
    pub population: f64,
    pub population_ipc: f64,
    pub population_requests: u64,
    pub zombie_prepare: f64,
    pub zombie_uploads: u32,
    pub zombie_rendered: u32,
    pub zombie_pending: usize,
    pub simulation: SimulationProfile,
    pub player_combat_ms: f64,
    pub world_lua_ms: f64,
    pub path: crate::desktop_zombie_paths::PathServiceMetrics,
    /// the menu session's frame under the scene (its Lua ticks and UI), outside `cpu`
    pub session: f64,
}

thread_local! {
    /// The last session frame's time, set by the menu's flow just before the scene's frame
    pub static SESSION_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

pub fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub struct Profiler {
    out: BufWriter<File>,
    start: Instant,
    frame: u64,
    intervals: Vec<f64>,
    submitted_intervals: u64,
}

impl Profiler {
    pub fn new(path: &Path) -> std::io::Result<Self> {
        let mut out = BufWriter::with_capacity(256 * 1024, File::create(path)?);
        writeln!(out,"frame,elapsed_ms,interval_ms,cpu_ms,simulation_ms,ticks,stream_ms,commits,color_upload_ms,depth_instances_ms,acquire_ms,draw_ms,ui_ms,present_ms,gpu_wait_ms,pending,color_patches,color_bytes,submitted,x,y,population_ms,population_ipc_ms,population_requests,zombie_prepare_ms,zombie_uploads,zombie_rendered,zombie_pending,sim_path_service_ms,sim_path_topology_scan_ms,sim_perception_ms,sim_zombie_update_ms,sim_contacts_ms,sim_active_actors,sim_los_queries,sim_los_hits,sim_shelter_queries,sim_shelter_hits,sim_player_combat_ms,sim_world_lua_ms,path_revision,path_queued,path_in_flight,path_submitted_total,path_completed_total,path_cancelled_total,path_stale_total,path_deferred_total,path_worker_last_ms,path_worker_max_ms,sim_combat_setup_ms,sim_combat_actor_admission_ms,sim_combat_marker_sync_ms,sim_combat_thump_ms,sim_player_preparation_ms,sim_player_controller_ms,sim_player_collision_ms,sim_player_attacks_ms,session_ms")?;
        Ok(Self {
            out,
            start: Instant::now(),
            frame: 0,
            intervals: Vec::new(),
            submitted_intervals: 0,
        })
    }
    pub fn record(&mut self, f: Frame) -> std::io::Result<()> {
        self.frame += 1;
        // First redraw includes startup work; it is recorded but excluded
        // from the steady-state frame-interval distribution.
        if self.frame > 1 && f.interval.is_finite() && f.interval >= 0.0 {
            self.intervals.push(f.interval);
            self.submitted_intervals += u64::from(f.submitted);
        }
        write!(self.out,"{},{:.3},{:.3},{:.3},{:.3},{},{:.3},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{},{:.3},{},{},{}",
            self.frame,ms(self.start),f.interval,f.cpu,f.sim,f.ticks,f.stream,f.commits,f.color,f.depth,f.acquire,f.draw,f.ui,f.present,f.gpu_wait,f.pending,f.color_patches,f.color_bytes,u8::from(f.submitted),f.x,f.y,f.population,f.population_ipc,f.population_requests,f.zombie_prepare,f.zombie_uploads,f.zombie_rendered,f.zombie_pending)?;
        let m = f.simulation;
        let p = f.path;
        writeln!(self.out,",{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{},{},{:.3},{:.3},{},{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}",
            m.path_service_ms,m.topology_scan_ms,m.perception_ms,m.zombie_update_ms,m.contacts_ms,m.actors,m.los_queries,m.los_hits,m.shelter_queries,m.shelter_hits,f.player_combat_ms,f.world_lua_ms,p.topology_revision,p.queued,p.in_flight,p.submitted,p.completed,p.cancelled,p.stale_results,p.deferred,p.worker_last_ms,p.worker_max_ms,
            m.combat_setup_ms,m.combat_actor_admission_ms,m.combat_marker_sync_ms,m.combat_thump_ms,m.player_preparation_ms,m.player_controller_ms,m.player_collision_ms,m.player_attacks_ms,f.session)
    }
}
fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() as f64 * p).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1)]
}
impl Drop for Profiler {
    fn drop(&mut self) {
        if let Err(e) = self.out.flush() {
            log::error!("frame profile flush: {e}");
        }
        if self.intervals.is_empty() {
            return;
        }
        self.intervals.sort_by(f64::total_cmp);
        let n = self.intervals.len();
        let seconds = self.intervals.iter().sum::<f64>() / 1000.0;
        if seconds > 0.0 {
            println!("PROFILE submitted n={} elapsed={seconds:.3}s rate={:.2}fps redraw_rate={:.2}fps (not display refresh)",
                self.submitted_intervals,self.submitted_intervals as f64/seconds,n as f64/seconds);
        }
        println!(
            "PROFILE intervals n={n} p50={:.2}ms p95={:.2}ms p99={:.2}ms p99.9={:.2}ms max={:.2}ms",
            percentile(&self.intervals, 0.5),
            percentile(&self.intervals, 0.95),
            percentile(&self.intervals, 0.99),
            percentile(&self.intervals, 0.999),
            self.intervals[n - 1]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nearest_rank_percentiles() {
        let a = [1., 2., 3., 4., 100.];
        assert_eq!(percentile(&a, 0.5), 3.);
        assert_eq!(percentile(&a, 0.99), 100.);
        assert_eq!(percentile(&a, 0.0), 1.);
    }
}
