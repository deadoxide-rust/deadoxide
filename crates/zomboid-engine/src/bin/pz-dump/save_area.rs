//! The Rust half of tests/original_probe/SaveProbeBase.java: load an area of the isolated profile's save headless and
//! hand the loaded cell to a case. `SaveArea::load` is bootWorld + loadCell (the chunk statics of a single-player
//! Continue, the meta grid's bounds, CellLoader.LoadCellBinaryChunk with the probe's redirected calls logged into
//! `host.out`), `drain_streamer` is drainStreamer (WorldStreamer.threadLoop until it is not busy). `cellload` is the
//! worked example; see the template at the top of SaveProbeBase.java for the steps of a new save-based case.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::iso::cell_loader::load_cell_binary_chunk_cell;
use zomboid_engine::zombie::iso::iso_cell::IsoCell;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_map::ChunkStatics;
use zomboid_engine::zombie::iso::world_streamer::{ChunkLoadHost, WorldStreamer};

pub fn chunk(c: &IsoChunk) -> String {
    format!("{} {} {}", c.wx, c.wy, c.load_id)
}

/// The probe's redirected calls: logged, the data load answers true.
pub struct Log {
    pub save: PathBuf,
    pub out: String,
}

impl ChunkLoadHost for Log {
    fn load_chunk(&mut self, c: &mut IsoChunk, wx: i32, wy: i32) -> bool {
        let disk = self
            .save
            .join("map")
            .join(wx.to_string())
            .join(format!("{wy}.bin"))
            .exists();
        let _ = writeln!(
            self.out,
            "LoadChunk {} {}",
            chunk(c),
            if disk { "disk" } else { "new" }
        );
        true
    }
    fn vehicles_load_chunk(&mut self, c: &mut IsoChunk) {
        let _ = writeln!(self.out, "VehiclesDB2.loadChunk {}", chunk(c));
    }
    fn load_in_world_streamer_thread(&mut self, c: &mut IsoChunk) {
        let _ = writeln!(self.out, "loadInWorldStreamerThread {}", chunk(c));
    }
    fn do_load_gridsquare(&mut self, c: &mut IsoChunk) {
        let _ = writeln!(self.out, "doLoadGridsquare {}", chunk(c));
    }
    fn set_cache(&mut self, c: &mut IsoChunk) {
        let _ = writeln!(self.out, "setCache {}", chunk(c));
    }
    fn debug_log(&mut self, line: &str) {
        let _ = writeln!(self.out, "{line}");
    }
    fn on_post_map_load(&mut self, wx: i32, wy: i32) {
        let _ = writeln!(self.out, "event OnPostMapLoad {wx} {wy}");
    }
}

/// A loaded save area: the statics (chunks, streamer, load queues), the logging host and the new cell.
pub struct SaveArea {
    pub st: ChunkStatics,
    pub host: Log,
    pub cell: IsoCell,
    /// IsoChunkMap.chunkGridWidth of the area.
    pub width: i32,
}

impl SaveArea {
    /// `args` are CellLoadProbe's after the save dir: `<worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>`
    /// (the player's square, the chunk map width, the meta grid's bounds in cells).
    pub fn load(save: &Path, args: &[String]) -> Result<SaveArea, String> {
        let n: Vec<i32> = args
            .iter()
            .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
            .collect::<Result<_, _>>()?;
        let [xa, ya, width, min_x, min_y, max_x, max_y] = n[..] else {
            return Err(
                "cellload: <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>".into(),
            );
        };
        let (wx, wy) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
        let mut st = ChunkStatics {
            chunk_grid_width: width,
            chunk_width_in_tiles: width * 8,
            world_xa: xa,
            world_ya: ya,
            ..ChunkStatics::default()
        };
        let mut host = Log {
            save: save.to_path_buf(),
            out: String::new(),
        };
        // zombie.iso.IsoMetaGrid.isValidChunk over the given bounds
        let valid = |x: i32, y: i32| {
            let (x, y) = (x * 8, y * 8);
            x >= min_x * 256 && x < (max_x + 1) * 256 && y >= min_y * 256 && y < (max_y + 1) * 256
        };
        let cell = load_cell_binary_chunk_cell(&mut st, &mut host, valid, false, false, wx, wy)?;
        Ok(SaveArea {
            st,
            host,
            cell,
            width,
        })
    }

    /// WorldStreamer.threadLoop until it is not busy; the number of loops.
    pub fn drain_streamer(&mut self) -> Result<i32, String> {
        let players = [None; 4];
        let mut loops = 0;
        while self.st.streamer.is_busy() {
            WorldStreamer::thread_loop(&mut self.st, &players, &mut self.host)?;
            loops += 1;
        }
        Ok(loops)
    }
}
