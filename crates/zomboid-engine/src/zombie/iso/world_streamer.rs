//! zombie.iso.WorldStreamer: the single-player side of the chunk loader thread (the job queue the chunk maps fill,
//! the thread loop that takes one job per pass, DoChunkAlways). The multiplayer request path, ChunkSaveWorker and the
//! PlayerDB / VehiclesDB2 updates of the loop are NOT PORTED (see `ChunkLoadHost`).
use std::cmp::Ordering;
use std::collections::VecDeque;

use super::iso_chunk::{IsoChunk, JobType};
use super::iso_chunk_map::ChunkStatics;
use super::vector2::Vector2;

/// The calls out of the chunk load that touch a chunk's data or other systems. The cell-load oracle redirects the same
/// calls in the original and logs them.
pub trait ChunkLoadHost {
    /// zombie.iso.IsoChunk.LoadChunk(int, int, ByteBuffer) with no buffer: the chunk's squares from the save's
    /// `map/<wx>/<wy>.bin`, else a brand-new chunk from the map. `false`: not loaded.
    fn load_chunk(&mut self, chunk: &mut IsoChunk, wx: i32, wy: i32) -> bool;
    /// `load_chunk` for the job's chunk `st.chunks[c]` at its own `wx`, `wy`, with the statics it may use
    /// (IsoChunkMap.chunkStore and IsoChunk.nextLoadID, which LoadBrandNew's pooled neighbours change). While it
    /// runs, `st.chunks[c]` holds an empty placeholder.
    fn load_chunk_in(&mut self, _st: &mut ChunkStatics, chunk: &mut IsoChunk) -> bool {
        let (wx, wy) = (chunk.wx, chunk.wy);
        self.load_chunk(chunk, wx, wy)
    }
    /// zombie.vehicles.VehiclesDB2.loadChunk
    fn vehicles_load_chunk(&mut self, chunk: &mut IsoChunk);
    /// zombie.iso.IsoChunk.loadInWorldStreamerThread
    fn load_in_world_streamer_thread(&mut self, chunk: &mut IsoChunk);
    /// zombie.iso.IsoChunk.doLoadGridsquare (Convert and SoftReset jobs)
    fn do_load_gridsquare(&mut self, chunk: &mut IsoChunk);
    /// zombie.iso.IsoChunk.setCache (IsoCell.setCacheChunk)
    fn set_cache(&mut self, chunk: &mut IsoChunk);
    /// zombie.debug.DebugLog.log
    fn debug_log(&mut self, line: &str);
    /// LuaEventManager.triggerEvent("OnPostMapLoad", cell, wx, wy)
    fn on_post_map_load(&mut self, wx: i32, wy: i32);
}

/// A player as WorldStreamer.ChunkComparator.init reads it from IsoPlayer.players: x, y, lastX, lastY.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComparatorPlayer {
    pub x: f32,
    pub y: f32,
    pub last_x: f32,
    pub last_y: f32,
}

/// zombie.iso.WorldStreamer (single player): `jobQueue` (ConcurrentLinkedQueue) and `jobList` (Stack), chunk handles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldStreamer {
    pub job_queue: VecDeque<usize>,
    pub job_list: Vec<usize>,
    /// WorldStreamer.comp's `pos`: (-1, -1) for a player slot without a player
    comp_pos: [Vector2; 4],
}

impl WorldStreamer {
    /// zombie.iso.WorldStreamer.addJob (not a server; the client's server request path is NOT PORTED)
    pub fn add_job(&mut self, chunks: &mut [IsoChunk], chunk: usize, wx: i32, wy: i32) {
        chunks[chunk].wx = wx;
        chunks[chunk].wy = wy;
        self.job_queue.push_back(chunk);
    }

    /// zombie.iso.WorldStreamer.isBusy (not a client): jobs queued or listed.
    pub fn is_busy(&self) -> bool {
        !self.job_queue.is_empty() || !self.job_list.is_empty()
    }

    /// zombie.iso.WorldStreamer.ChunkComparator.init: each player's position, or 10 squares ahead of it when it moved.
    fn comp_init(&mut self, players: &[Option<ComparatorPlayer>; 4]) {
        for (pos, player) in self.comp_pos.iter_mut().zip(players) {
            pos.x = -1.0;
            pos.y = -1.0;
            if let Some(p) = player {
                if p.last_x == p.x && p.last_y == p.y {
                    pos.x = p.x;
                    pos.y = p.y;
                } else {
                    pos.x = p.x - p.last_x;
                    pos.y = p.y - p.last_y;
                    pos.normalize();
                    pos.set_length(10.0);
                    pos.x += p.x;
                    pos.y += p.y;
                }
            }
        }
    }

    /// zombie.iso.WorldStreamer.ChunkComparator.compare: the chunk nearer a player sorts later (1 when a is nearer).
    fn compare(&self, a: &IsoChunk, b: &IsoChunk) -> Ordering {
        let mut a_score = f32::MAX;
        let mut b_score = f32::MAX;
        for pos in &self.comp_pos {
            if pos.x != -1.0 || pos.y != -1.0 {
                a_score = a_score.min(distance_to_squared(
                    pos.x,
                    pos.y,
                    (a.wx * 8) as f32 + 4.0,
                    (a.wy * 8) as f32 + 4.0,
                ));
                b_score = b_score.min(distance_to_squared(
                    pos.x,
                    pos.y,
                    (b.wx * 8) as f32 + 4.0,
                    (b.wy * 8) as f32 + 4.0,
                ));
            }
        }
        if a_score < b_score {
            Ordering::Greater
        } else if a_score > b_score {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    }

    /// zombie.iso.WorldStreamer.threadLoop, single player: the queued jobs move to the list (a duplicate is logged and
    /// dropped), jobs whose chunk lost every chunk map go back to `IsoChunkMap.chunkStore` (`resetForStore` is NOT
    /// PORTED: such a job returns an error), the list is sorted by ChunkComparator (Collections.sort is stable) and
    /// the last job runs through DoChunk. Its sleeps, ChunkSaveWorker.Update, PlayerDB.updateWorldStreamer and
    /// VehiclesDB2.updateWorldStreamer do nothing here.
    pub fn thread_loop(
        st: &mut ChunkStatics,
        players: &[Option<ComparatorPlayer>; 4],
        host: &mut impl ChunkLoadHost,
    ) -> Result<(), String> {
        while let Some(chunk) = st.streamer.job_queue.pop_front() {
            if st.streamer.job_list.contains(&chunk) {
                host.debug_log("Ignoring duplicate chunk added to WorldStreamer.jobList");
            } else {
                st.streamer.job_list.push(chunk);
            }
        }
        if st.streamer.job_list.is_empty() {
            return Ok(());
        }
        for i in (0..st.streamer.job_list.len()).rev() {
            if st.chunks[st.streamer.job_list[i]].refs.is_empty() {
                return Err(
                    "not ported: IsoChunk.resetForStore (a job whose chunk has no chunk map)"
                        .into(),
                );
            }
        }
        let mut chunk = None;
        if !st.streamer.job_list.is_empty() {
            st.streamer.comp_init(players);
            let mut list = std::mem::take(&mut st.streamer.job_list);
            list.sort_by(|&a, &b| st.streamer.compare(&st.chunks[a], &st.chunks[b]));
            chunk = list.pop();
            st.streamer.job_list = list;
        }
        if let Some(c) = chunk {
            if st.chunks[c].refs.is_empty() {
                return Err(
                    "not ported: IsoChunk.resetForStore (a job whose chunk has no chunk map)"
                        .into(),
                );
            }
            Self::do_chunk_always(st, c, host);
        }
        Ok(())
    }

    /// zombie.iso.WorldStreamer.DoChunkAlways (no buffer from a server; the debug slow-load sleep is not modelled)
    pub fn do_chunk_always(st: &mut ChunkStatics, c: usize, host: &mut impl ChunkLoadHost) {
        let mut chunk = std::mem::take(&mut st.chunks[c]);
        let loaded = host.load_chunk_in(st, &mut chunk);
        st.chunks[c] = chunk;
        if loaded {
            host.vehicles_load_chunk(&mut st.chunks[c]);
            let chunk = &mut st.chunks[c];
            if chunk.job_type != JobType::Convert && chunk.job_type != JobType::SoftReset {
                if !chunk.refs.is_empty() {
                    host.load_in_world_streamer_thread(chunk);
                }
                st.load_grid_square.push_back(c);
            } else {
                host.do_load_gridsquare(chunk);
                chunk.mark_loaded();
            }
        }
    }
}

/// zombie.iso.IsoUtils.DistanceToSquared(float, float, float, float): `(float) (Math.pow(dx, 2.0) + Math.pow(dy, 2.0))`
/// with the differences in float.
fn distance_to_squared(from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> f32 {
    let dx = f64::from(to_x - from_x);
    let dy = f64::from(to_y - from_y);
    (dx * dx + dy * dy) as f32
}
