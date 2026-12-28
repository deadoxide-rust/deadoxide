//! zombie.iso.areas.isoregion.IsoRegionWorker.loadSaveMap and the part of the worker thread that applies the loaded
//! jobs (`JobChunkUpdate.readChunksPacket` into the worker's `rootBuffer`).
use super::data::DataRoot;
use super::hash;
use super::job_chunk_update::{JobChunkUpdate, FILE_BUFFER_SIZE};
use crate::java_nio::ByteBuffer;
use crate::zombie::iso::iso_chunk::IsoChunk;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::sprite_details::{
    iso_flag_type::IsoFlagType as F, iso_object_type::IsoObjectType as T,
};

/// zombie.iso.areas.isoregion.IsoRegionWorker, the load side.
#[derive(Debug, Default)]
pub struct IsoRegionWorker {
    pub root_buffer: DataRoot,
    pub discovered_chunks: Vec<i32>,
    pub thread_discovered_chunks: Vec<i32>,
    /// The queued `ChunkUpdate` jobs, in order.
    jobs: Vec<JobChunkUpdate>,
    /// `lastThreadDiscoveredChunksSize`
    last_thread_discovered: usize,
    /// The static `byteBuffer` the chunk files are read into (zeros when the probe starts a load).
    file_buffer: Vec<u8>,
}

/// A square whose flags changed (IsoRegions.squareChanged): where, whether something was taken away, its flags now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SquareChange {
    pub at: (i32, i32, i32),
    pub removal: bool,
    pub flags: u8,
}

/// zombie.iso.areas.isoregion.IsoRegions.calculateSquareFlags
pub fn calculate_square_flags(gs: Option<&IsoGridSquare>) -> u8 {
    let Some(gs) = gs else { return 0 };
    let mut flags = 0;
    if gs.has(F::solidfloor) {
        flags |= 16;
    }
    if gs.has(F::cutN) || gs.has_type(T::doorFrN) {
        flags |= 1;
        if gs.has(F::WindowN) || gs.has(F::windowN) || gs.has(F::DoorWallN) {
            flags |= 4;
        }
    }
    if !gs.has(F::WallSE) && (gs.has(F::cutW) || gs.has_type(T::doorFrW)) {
        flags |= 2;
        if gs.has(F::WindowW) || gs.has(F::windowW) || gs.has(F::DoorWallW) {
            flags |= 8;
        }
    }
    if gs.has_stairs() {
        flags |= 32;
    }
    flags
}

/// zombie.iso.areas.isoregion.ChunkUpdate.writeIsoChunkIntoBuffer
fn write_iso_chunk(c: &IsoChunk, max: i32) -> Vec<u8> {
    let n = (max + 1) * 8 * 8;
    let mut out = Vec::with_capacity(12 + n as usize);
    for v in [n + 12, max, n] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    for z in 0..=max {
        let level = c.get_squares_for_level(z).iter();
        out.extend(level.map(|q| calculate_square_flags(q.as_deref())));
        // a level only `EnsureSurroundNotNull` made: empty squares
        out.resize(12 + (z as usize + 1) * 64, 0);
    }
    out
}

/// The highest level of a chunk of the world. IsoChunk.loadInMainThread makes the empty squares around a neighbour chunk's
/// objects (EnsureSurroundNotNull), which raises `maxLevel`; the port's chunks do not have these squares.
fn max_level<'a>(c: &'a IsoChunk, chunk: &impl Fn(i32, i32) -> Option<&'a IsoChunk>) -> i32 {
    let mut max = c.get_max_level();
    let edge = |d: i32| match d {
        -1 => 7..=7,
        0 => 0..=7,
        _ => 0..=0,
    };
    for (dx, dy) in crate::zombie::lua::building::around() {
        let Some(near) = chunk(c.wx + dx, c.wy + dy) else {
            continue;
        };
        let used = |z: i32| {
            let filled = |x, y| {
                let q = near.get_grid_square(x, y, z);
                q.is_some_and(|q| !q.objects.is_empty())
            };
            edge(dy).any(|y| edge(dx).any(|x| filled(x, y)))
        };
        let top = (max + 1..=near.get_max_level()).rev().find(|z| used(*z));
        max = top.unwrap_or(max);
    }
    max
}

impl IsoRegionWorker {
    /// `addSquareChangedJob` with `readSurroundingChunks(chunkX, chunkY, 7, _)`, and the worker thread's part of it at once:
    /// the squares go in `rootBuffer`. Gives the files that `ApplyChanges` writes, by their names in `isoregiondata`.
    /// `chunk` is IsoCell.getChunk. Regions are not made from the flags (IsoRegions' notes).
    pub fn square_changed<'a>(
        &mut self,
        change: SquareChange,
        chunk_grid_width: i32,
        chunk: impl Fn(i32, i32) -> Option<&'a IsoChunk>,
    ) -> Vec<(String, Vec<u8>)> {
        let (x, y, z) = change.at;
        if z < 0 {
            return Vec::new();
        }
        let (chunk_x, chunk_y) = (x / 8, y / 8);
        let mut changed = Vec::new();
        if self.discovered_chunks.contains(&hash(chunk_x, chunk_y)) {
            self.root_buffer
                .update_existing_square(change.at, change.flags);
            changed.push((chunk_x, chunk_y));
        } else if change.removal {
            return Vec::new();
        }
        let mut sides = 1;
        if 7 <= chunk_grid_width {
            sides = 7 / 2;
            if sides + sides >= chunk_grid_width {
                sides -= 1;
            }
        }
        for xx in chunk_x - sides..=chunk_x + sides {
            for yy in chunk_y - sides..=chunk_y + sides {
                let id = hash(xx, yy);
                let Some(c) = chunk(xx, yy).filter(|_| !self.discovered_chunks.contains(&id))
                else {
                    continue;
                };
                self.discovered_chunks.push(id);
                if !self.thread_discovered_chunks.contains(&id) {
                    self.thread_discovered_chunks.push(id);
                }
                let data = write_iso_chunk(c, max_level(c, &chunk));
                self.root_buffer.select_chunk_creating(xx * 8, yy * 8).load(
                    &mut ByteBuffer::wrap(&data),
                    253,
                    true,
                );
                changed.push((xx, yy));
            }
        }
        // JobChunkUpdate.saveChunksToDisk: a block of the buffer is a file
        let mut files = Vec::new();
        for (cx, cy) in changed {
            let Some(c) = self.root_buffer.get_data_chunk(cx, cy) else {
                continue;
            };
            let data = c.save();
            let mut file = Vec::with_capacity(16 + data.len());
            for v in [data.len() as i32 + 16, 253, cx, cy] {
                file.extend_from_slice(&v.to_be_bytes());
            }
            file.extend_from_slice(&data);
            files.push((format!("datachunk_{cx}_{cy}.bin"), file));
        }
        let known = &self.thread_discovered_chunks;
        if known.len() > self.last_thread_discovered {
            let numbers = [253, known.len() as i32];
            let all = numbers.iter().chain(known);
            let header = all.flat_map(|v| v.to_be_bytes()).collect();
            files.push(("RegionHeader.bin".to_string(), header));
            self.last_thread_discovered = known.len();
        }
        files
    }

    pub fn new() -> Self {
        IsoRegionWorker {
            file_buffer: vec![0; FILE_BUFFER_SIZE],
            ..Default::default()
        }
    }

    /// `loadSaveMap`: the header's list of known chunks, then every `datachunk_*.bin` (`chunk_files`, in the order the
    /// directory is listed) packed into jobs. A failure is the exception the method logs: it stops the load and
    /// leaves the jobs queued so far. Returns it.
    pub fn load_save_map(
        &mut self,
        header: Option<&[u8]>,
        chunk_files: &[Vec<u8>],
    ) -> Result<(), String> {
        let mut header_known_chunks: Vec<i32> = Vec::new();
        let mut has_read_header = false;
        if let Some(header) = header {
            let mut input = ByteBuffer::wrap(header);
            has_read_header = true;
            let _world_vers = input.get_int()?;
            let size = input.get_int()?;
            for _ in 0..size.max(0) {
                header_known_chunks.push(input.get_int()?);
            }
        }
        let mut j = JobChunkUpdate::default();
        let mut loaded_stuff = false;
        for file in chunk_files {
            // bb.clear(); len = inStream.read(bb.array()); bb.limit(len)
            if file.is_empty() {
                return Err(
                    "java.lang.IllegalArgumentException: newLimit < 0: (-1 < 0)".to_string()
                );
            }
            let len = file.len().min(FILE_BUFFER_SIZE);
            self.file_buffer[..len].copy_from_slice(&file[..len]);
            let mut bb = ByteBuffer::wrap(&self.file_buffer[..len]);
            let _l = bb.get_int()?;
            let _vers = bb.get_int()?;
            let x = bb.get_int()?;
            let y = bb.get_int()?;
            let hashid = hash(x, y);
            if !self.discovered_chunks.contains(&hashid) {
                self.discovered_chunks.push(hashid);
            }
            if let Some(i) = header_known_chunks.iter().position(|&h| h == hashid) {
                header_known_chunks.remove(i);
            }
            if !j.can_add_chunk() {
                self.jobs.push(std::mem::take(&mut j));
            }
            j.add_chunk_from_file(&self.file_buffer, len)?;
            loaded_stuff = true;
        }
        if j.chunk_count > 0 {
            self.jobs.push(j);
        }
        let _ = loaded_stuff;
        if has_read_header && !header_known_chunks.is_empty() {
            return Err(format!(
                "IsoRegion: {} previously discovered chunks have not been loaded.",
                header_known_chunks.len()
            ));
        }
        Ok(())
    }

    /// `loadSaveMap` of the save's `isoregiondata` (sorted by name, where the original takes the file system's order), its
    /// jobs applied at once.
    pub fn load_folder(&mut self, dir: &std::path::Path) -> Result<(), String> {
        let header = std::fs::read(dir.join("RegionHeader.bin")).ok();
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        names.retain(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.starts_with("datachunk_") && name.ends_with(".bin")
        });
        names.sort();
        let files: Vec<Vec<u8>> = names.iter().flat_map(std::fs::read).collect();
        let loaded = self.load_save_map(header.as_deref(), &files);
        self.apply_jobs();
        self.last_thread_discovered = self.thread_discovered_chunks.len();
        loaded
    }

    /// What the worker thread does with the queued `ChunkUpdate` jobs: `readChunksPacket` into `rootBuffer`.
    pub fn apply_jobs(&mut self) {
        for job in std::mem::take(&mut self.jobs) {
            job.read_chunks_packet(&mut self.root_buffer, &mut self.thread_discovered_chunks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall built where no chunk is known: the chunk goes in the header and in a file, and both load back.
    #[test]
    fn a_built_wall_is_written_and_read_back() {
        let mut c = IsoChunk::default();
        (c.wx, c.wy, c.loaded) = (10, 20, true);
        let mut q = IsoGridSquare::new(83, 165, 0);
        q.properties.set(F::solidfloor);
        q.properties.set(F::cutN);
        c.set_square(3, 5, 0, Some(q));
        let change = |removal, flags| SquareChange {
            at: (83, 165, 0),
            removal,
            flags,
        };
        let chunk = |wx, wy| ((wx, wy) == (10, 20)).then_some(&c);
        let mut w = IsoRegionWorker::new();
        // taking away in an unknown chunk is not noted
        assert!(w.square_changed(change(true, 0), 13, chunk).is_empty());
        let files = w.square_changed(change(false, 17), 13, chunk);
        let names: Vec<_> = files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["datachunk_10_20.bin", "RegionHeader.bin"]);
        // length, version, chunk, then DataChunk: its length, highest level, 64 flags
        assert_eq!(files[0].1.len(), 16 + 12 + 64);
        assert_eq!(files[0].1[16 + 12 + 5 * 8 + 3], 17);

        let mut read = IsoRegionWorker::new();
        read.load_save_map(Some(&files[1].1), &[files[0].1.clone()])
            .expect("loads");
        read.apply_jobs();
        assert_eq!(read.root_buffer.get_square_flags(83, 165, 0), Ok(17));
        // the wall goes: only its square changes, and the header is not written again
        let files = read.square_changed(change(true, 16), 13, chunk);
        assert_eq!(read.root_buffer.get_square_flags(83, 165, 0), Ok(16));
        assert_eq!(files[0].0, "datachunk_10_20.bin");
    }
}
