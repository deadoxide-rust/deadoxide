//! zombie.iso.IsoChunkMap: a player's window of chunks around its position. So far what the first cell load uses:
//! the constructor, setInitialPos, LoadChunk, setChunkDirect, getChunk, calculateZExtentsForChunkMap and the statics
//! they share (`ChunkStatics`).
use std::collections::{HashMap, VecDeque};

use super::iso_chunk::{IsoChunk, JobType};
use super::world_streamer::{ChunkLoadHost, WorldStreamer};

/// IsoChunkMap.START_CHUNK_GRID_WIDTH (the initial `chunkGridWidth`)
pub const START_CHUNK_GRID_WIDTH: i32 = 13;
/// IsoChunkMap.chunkStore's capacity (CappedConcurrentQueue(1024))
const CHUNK_STORE_CAP: usize = 1024;

/// The Java statics the cell load shares, and the IsoChunk objects it makes (a Java reference to an IsoChunk is an
/// index into `chunks`): IsoChunkMap's `SharedChunks`, `chunkStore`, `worldXa`/`worldYa`, `chunkGridWidth`,
/// `chunkWidthInTiles`; IsoChunk's `nextLoadID` and `loadGridSquare`; `WorldStreamer.instance`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkStatics {
    pub chunks: Vec<IsoChunk>,
    /// IsoChunkMap.SharedChunks: `(wx << 16) + wy` -> chunk
    pub shared_chunks: HashMap<i32, usize>,
    /// IsoChunkMap.chunkStore: chunks put back for reuse
    pub chunk_store: VecDeque<usize>,
    pub world_xa: i32,
    pub world_ya: i32,
    pub chunk_grid_width: i32,
    pub chunk_width_in_tiles: i32,
    /// IsoChunk.nextLoadID
    pub next_load_id: i16,
    /// IsoChunk.loadGridSquare: the chunks the streamer loaded, for the main thread
    pub load_grid_square: VecDeque<usize>,
    pub streamer: WorldStreamer,
    /// zombie.characters.IsoPlayer.assumedPlayer (written by the cell load)
    pub assumed_player: i32,
    /// zombie.iso.IsoChunk.doServerRequests
    pub do_server_requests: bool,
}

impl Default for ChunkStatics {
    /// The statics' initial values: IsoChunkMap.worldXa = 11702, worldYa = 6896, chunkGridWidth = 13.
    fn default() -> Self {
        ChunkStatics {
            chunks: Vec::new(),
            shared_chunks: HashMap::new(),
            chunk_store: VecDeque::new(),
            world_xa: 11702,
            world_ya: 6896,
            chunk_grid_width: START_CHUNK_GRID_WIDTH,
            chunk_width_in_tiles: 8 * START_CHUNK_GRID_WIDTH,
            next_load_id: 0,
            load_grid_square: VecDeque::new(),
            streamer: WorldStreamer::default(),
            assumed_player: 0,
            do_server_requests: true,
        }
    }
}

impl ChunkStatics {
    /// zombie.iso.IsoChunk.assignLoadID
    fn assign_load_id(&mut self, c: usize) -> Result<(), String> {
        if self.chunks[c].load_id != -1 {
            return Err(
                "java.lang.IllegalStateException: IsoChunk was already assigned a valid loadID"
                    .into(),
            );
        }
        self.chunks[c].load_id = self.next_load_id;
        self.next_load_id = self.next_load_id.wrapping_add(1);
        if self.next_load_id == 32767 {
            self.next_load_id = 0;
        }
        Ok(())
    }

    /// zombie.iso.IsoChunkMap.chunkStore.poll, else `new IsoChunk(cell)`
    fn new_chunk(&mut self) -> usize {
        if let Some(c) = self.chunk_store.pop_front() {
            return c;
        }
        self.chunks.push(IsoChunk::new(0, 0));
        self.chunks.len() - 1
    }

    /// IsoChunkMap.chunkStore.add (CappedConcurrentQueue: refused when full)
    pub fn store_chunk(&mut self, c: usize) -> bool {
        if self.chunk_store.len() >= CHUNK_STORE_CAP {
            return false;
        }
        self.chunk_store.push_back(c);
        true
    }
}

/// zombie.iso.IsoChunkMap.chunkMapSquareToChunkMapChunkXY: int division (truncation).
fn chunk_map_square_to_chunk_map_chunk_xy(xy: i32) -> i32 {
    xy / 8
}

/// The key of IsoChunkMap.SharedChunks: `(wx << 16) + wy` in int arithmetic.
pub fn shared_key(wx: i32, wy: i32) -> i32 {
    (wx << 16).wrapping_add(wy)
}

/// zombie.iso.IsoChunkMap (one player's map of chunks; `chunksSwapA` / `chunksSwapB` hold chunk handles)
#[derive(Clone, Debug, PartialEq)]
pub struct IsoChunkMap {
    pub player_id: i32,
    pub ignore: bool,
    pub world_x: i32,
    pub world_y: i32,
    pub chunks_swap_a: Vec<Option<usize>>,
    pub chunks_swap_b: Vec<Option<usize>>,
    pub read_buffer_a: bool,
    pub x_min_tiles: i32,
    pub y_min_tiles: i32,
    pub x_max_tiles: i32,
    pub y_max_tiles: i32,
    /// IsoChunkMap.maxHeight / minHeight: the highest and lowest level of the map's chunks (calculateZExtentsForChunkMap)
    pub max_height: i32,
    pub min_height: i32,
}

impl IsoChunkMap {
    /// zombie.iso.IsoChunkMap(IsoCell): `worldX`/`worldY` from the statics `worldXa`/`worldYa`, both swap arrays
    /// `chunkGridWidth²` long. (`WorldReuserThread.instance.finished = false` has no counterpart: the reuser thread is
    /// NOT PORTED.)
    pub fn new(st: &ChunkStatics) -> Self {
        let n = (st.chunk_grid_width * st.chunk_grid_width) as usize;
        IsoChunkMap {
            player_id: 0,
            ignore: false,
            world_x: chunk_map_square_to_chunk_map_chunk_xy(st.world_xa),
            world_y: chunk_map_square_to_chunk_map_chunk_xy(st.world_ya),
            chunks_swap_a: vec![None; n],
            chunks_swap_b: vec![None; n],
            read_buffer_a: true,
            x_min_tiles: -1,
            y_min_tiles: -1,
            x_max_tiles: -1,
            y_max_tiles: -1,
            max_height: 0,
            min_height: 0,
        }
    }

    /// zombie.iso.IsoChunkMap.getWorldXMinTiles / getWorldYMinTiles, read without filling the cache: the cached value
    /// when set, else `(worldX - chunkGridWidth / 2) * 8`.
    pub fn world_min_tiles(&self, st: &ChunkStatics) -> (i32, i32) {
        let x = if self.x_min_tiles != -1 {
            self.x_min_tiles
        } else {
            (self.world_x - st.chunk_grid_width / 2) * 8
        };
        let y = if self.y_min_tiles != -1 {
            self.y_min_tiles
        } else {
            (self.world_y - st.chunk_grid_width / 2) * 8
        };
        (x, y)
    }

    /// zombie.iso.IsoChunkMap.getGridSquareDirect: the square at chunk-map tile (x, y) and world level z, None
    /// outside the map, past levels -32..=31, or in a chunk that is missing or not loaded.
    pub fn get_grid_square_direct<'a>(
        &self,
        st: &'a ChunkStatics,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<Option<&'a super::iso_grid_square::IsoGridSquare>, String> {
        let width = st.chunk_width_in_tiles;
        if x < 0 || x >= width || y < 0 || y >= width || !(-32..=31).contains(&z) {
            return Ok(None);
        }
        let Some(c) = self.get_chunk(st, x / 8, y / 8)? else {
            return Ok(None);
        };
        let Some(chunk) = st.chunks.get(c) else {
            return Ok(None);
        };
        if !chunk.loaded {
            return Ok(None);
        }
        Ok(chunk.get_grid_square(x % 8, y % 8, z))
    }

    /// zombie.iso.IsoCell.getGridSquare(int, int, int) on a client with this one chunk map (IsoPlayer.numPlayers 1):
    /// world tile (x, y, z) through `getGridSquareDirect` when the map is not ignored and the tile lies in it.
    pub fn cell_grid_square<'a>(
        &self,
        st: &'a ChunkStatics,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<Option<&'a super::iso_grid_square::IsoGridSquare>, String> {
        if self.ignore {
            return Ok(None);
        }
        let stride = st.chunk_width_in_tiles;
        let (min_x, min_y) = self.world_min_tiles(st);
        let (sx, sy) = (x - min_x, y - min_y);
        if (-32..=31).contains(&z) && sx >= 0 && sx < stride && sy >= 0 && sy < stride {
            return self.get_grid_square_direct(st, sx, sy, z);
        }
        Ok(None)
    }

    /// zombie.iso.IsoChunkMap.setInitialPos
    pub fn set_initial_pos(&mut self, wx: i32, wy: i32) {
        self.world_x = wx;
        self.world_y = wy;
        self.x_min_tiles = -1;
        self.x_max_tiles = -1;
        self.y_min_tiles = -1;
        self.y_max_tiles = -1;
    }

    /// zombie.iso.IsoChunkMap.setChunk(int, int, IsoChunk)
    fn set_chunk(&mut self, st: &ChunkStatics, x: i32, y: i32, c: Option<usize>) {
        let i = (st.chunk_grid_width * y + x) as usize;
        if self.read_buffer_a {
            self.chunks_swap_a[i] = c;
        } else {
            self.chunks_swap_b[i] = c;
        }
    }

    /// zombie.iso.IsoChunkMap.getChunk(int, int): the read buffer's chunk at chunk-map position (x, y), None outside
    /// the static `chunkGridWidth` square. An index past the array (the static width grew after the map was made) is
    /// Java's ArrayIndexOutOfBoundsException, an error here.
    pub fn get_chunk(&self, st: &ChunkStatics, x: i32, y: i32) -> Result<Option<usize>, String> {
        let w = st.chunk_grid_width;
        if x < 0 || x >= w || y < 0 || y >= w {
            return Ok(None);
        }
        let i = w * y + x;
        let chunks = if self.read_buffer_a {
            &self.chunks_swap_a
        } else {
            &self.chunks_swap_b
        };
        match usize::try_from(i).ok().and_then(|i| chunks.get(i)) {
            Some(&c) => Ok(c),
            None => Err(format!(
                "java.lang.ArrayIndexOutOfBoundsException: Index {i} out of bounds for length {}",
                chunks.len()
            )),
        }
    }

    /// zombie.iso.IsoChunkMap.calculateZExtentsForChunkMap: `maxHeight` / `minHeight` from the chunks' maxLevel /
    /// minLevel, both starting at 0. As in the original both loops run to `chunksSwapA.length` (the square of the
    /// width the map was made with) and getChunk drops what lies outside the static `chunkGridWidth`. An error (see
    /// `get_chunk`) leaves both fields unchanged, as the original's exception does.
    pub fn calculate_z_extents_for_chunk_map(&mut self, st: &ChunkStatics) -> Result<(), String> {
        let mut max = 0;
        let mut min = 0;
        let n = self.chunks_swap_a.len() as i32;
        for xx in 0..n {
            for yy in 0..n {
                if let Some(c) = self.get_chunk(st, xx, yy)? {
                    max = st.chunks[c].get_max_level().max(max);
                    min = min.min(st.chunks[c].get_min_level());
                }
            }
        }
        self.max_height = max;
        self.min_height = min;
        Ok(())
    }

    /// zombie.iso.IsoChunkMap.LoadChunk: a chunk another map already shares goes straight into this map (setCache,
    /// setChunk, refs); otherwise a stored or new chunk gets a load id, becomes shared and goes to the World Streamer.
    pub fn load_chunk(
        &mut self,
        st: &mut ChunkStatics,
        host: &mut impl ChunkLoadHost,
        wx: i32,
        wy: i32,
        x: i32,
        y: i32,
    ) -> Result<(), String> {
        let key = shared_key(wx, wy);
        if let Some(&c) = st.shared_chunks.get(&key) {
            host.set_cache(&mut st.chunks[c]);
            self.set_chunk(st, x, y, Some(c));
            st.chunks[c].refs.push(self.player_id);
        } else {
            let c = st.new_chunk();
            st.assign_load_id(c)?;
            st.shared_chunks.insert(key, c);
            st.chunks[c].refs.push(self.player_id);
            st.streamer.add_job(&mut st.chunks, c, wx, wy);
        }
        Ok(())
    }

    /// zombie.iso.IsoChunkMap.setChunkDirect (no lock; the lock-time debug log is not modelled): a chunk inside the
    /// grid goes into the read buffer's slot and is marked loaded (a None job also gets setCache).
    pub fn set_chunk_direct(
        &mut self,
        st: &mut ChunkStatics,
        host: &mut impl ChunkLoadHost,
        c: usize,
    ) -> bool {
        let w = st.chunk_grid_width;
        let chunk = &st.chunks[c];
        let mut x = chunk.wx - self.world_x;
        let mut y = chunk.wy - self.world_y;
        x += w / 2;
        y += w / 2;
        if chunk.job_type == JobType::Convert {
            x = 0;
            y = 0;
        }
        if !chunk.refs.is_empty() && x >= 0 && y >= 0 && x < w && y < w {
            let i = (w * y + x) as usize;
            if self.read_buffer_a {
                self.chunks_swap_a[i] = Some(c);
            } else {
                self.chunks_swap_b[i] = Some(c);
            }
            let chunk = &mut st.chunks[c];
            chunk.mark_loaded();
            if chunk.job_type == JobType::None {
                host.set_cache(chunk);
            }
            true
        } else {
            let me = self.player_id;
            let chunk = &mut st.chunks[c];
            if let Some(i) = chunk.refs.iter().position(|&r| r == me) {
                chunk.refs.remove(i);
                if chunk.refs.is_empty() {
                    let key = shared_key(chunk.wx, chunk.wy);
                    st.shared_chunks.remove(&key);
                }
            }
            false
        }
    }
}

impl ChunkStatics {
    /// zombie.iso.IsoChunkMap.CalcChunkWidth: `debug_sizes` are DebugOptions' World.ChunkMap.13x13, 11x11, 9x9, 7x7
    /// and 5x5 (the first set one wins); otherwise 13 × 1.5 × the screen's scale to 1920x1080 (at most 1), made odd,
    /// at most 19.
    pub fn calc_chunk_width(
        &mut self,
        debug_sizes: [bool; 5],
        screen_width: i32,
        screen_height: i32,
    ) {
        if let Some(i) = debug_sizes.iter().position(|&b| b) {
            self.chunk_grid_width = [13, 11, 9, 7, 5][i];
        } else {
            let delx = screen_width as f32 / 1920.0;
            let dely = screen_height as f32 / 1080.0;
            let mut del = delx.max(dely);
            if del > 1.0 {
                del = 1.0;
            }
            // (int) (13.0F * del * 1.5): the float product widened to double for the * 1.5
            self.chunk_grid_width = (f64::from(13.0f32 * del) * 1.5) as i32;
            if self.chunk_grid_width / 2 * 2 == self.chunk_grid_width {
                self.chunk_grid_width += 1;
            }
            self.chunk_grid_width = self.chunk_grid_width.min(19);
        }
        self.chunk_width_in_tiles = self.chunk_grid_width * 8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The widths CalcChunkWidth gives, worked out by hand from the Java: 1920x1080 → (int) 19.5 = 19; 1280x720 →
    /// (int) (8.666667 × 1.5) = 13; 800x600 → del 0.5555556, (int) 10.833 = 10, even → 11.
    #[test]
    fn calc_chunk_width_by_screen() {
        let mut st = ChunkStatics::default();
        for (w, h, want) in [
            (1920, 1080, 19),
            (3840, 2160, 19),
            (1280, 720, 13),
            (800, 600, 11),
        ] {
            st.calc_chunk_width([false; 5], w, h);
            assert_eq!(
                (st.chunk_grid_width, st.chunk_width_in_tiles),
                (want, want * 8),
                "{w}x{h}"
            );
        }
        st.calc_chunk_width([false, false, true, true, false], 1920, 1080);
        assert_eq!(st.chunk_grid_width, 9);
    }
}
