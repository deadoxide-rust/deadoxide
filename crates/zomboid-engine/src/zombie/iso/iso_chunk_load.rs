//! zombie.iso.IsoChunk.LoadChunk on a single-player World Streamer job (no buffer from a server): the chunk's squares
//! and objects from the save's `map/<wx>/<wy>.bin` (`LoadOrCreate` → `LoadFromDisk`, read by `chunk_save`), else a
//! brand-new chunk from the map's lotpacks (`LoadBrandNew`, the 2x2 block through `CellLoader.LoadCellBinaryChunk`).
//! A save that fails to load is logged (`ExceptionLogger.logException`), blammed and made brand new.
//!
//! `Rand` is drawn in the original's order (rooms and buildings made on first contact while squares load, tree and
//! vegetation tints of brand-new chunks, the three neighbours of a brand-new chunk included). What state the real
//! game's `Rand` is in when the first chunk loads is UNKNOWN (unmeasured); the caller hands in one explicit
//! generator.
//!
//! NOT PORTED (reported in `ChunkLoadContext::not_ported`): `WorldGenChunk.generateChunks` (`IsoChunk.doWorldgen`,
//! true unless a server's config turns it off), `ZoneGenerator.genForaging` (`IsoChunk.doForaging`, likewise),
//! `IsoChunk.BackupBlam` (a copy of the broken file into the save's `blam` folder: never written here, the
//! player's save is not touched) and the chunk save's own gaps (`chunk_save` answers "... is not ported").
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use super::cell_loader::{self, LoadContext};
use super::chunk_save::SaveLoadContext;
use super::iso_chunk::IsoChunk;
use super::iso_chunk_map::ChunkStatics;
use super::iso_meta_grid::IsoMetaGrid;
use super::new_map_binary_file;
use super::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::java::JavaRandom;
use crate::zombie::basements::BasementPlacement;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::world::dictionary_data::DictionaryData;

/// IsoChunk.getFromPool / IsoChunkMap.chunkStore as `LoadBrandNew` uses them.
pub trait ChunkPool {
    /// zombie.iso.IsoChunk.getFromPool: `IsoChunkMap.chunkStore.poll()`, else `new IsoChunk(null)`; then
    /// `assignLoadID` (an `IllegalStateException` if the chunk already has a load id).
    fn get_from_pool(&mut self) -> Result<IsoChunk, String>;
    /// IsoChunkMap.chunkStore.add (a capped queue refuses a chunk when full; the chunk is then dropped)
    fn add_to_store(&mut self, chunk: IsoChunk);
}

/// zombie.iso.IsoChunk.assignLoadID on a chunk and IsoChunk.nextLoadID.
pub fn assign_load_id(chunk: &mut IsoChunk, next_load_id: &mut i16) -> Result<(), String> {
    if chunk.load_id != -1 {
        return Err(
            "java.lang.IllegalStateException: IsoChunk was already assigned a valid loadID".into(),
        );
    }
    chunk.load_id = *next_load_id;
    *next_load_id = next_load_id.wrapping_add(1);
    if *next_load_id == 32767 {
        *next_load_id = 0;
    }
    Ok(())
}

/// A chunk store of its own (for a probe without IsoChunkMap's statics): IsoChunkMap.chunkStore and
/// IsoChunk.nextLoadID.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkStore {
    pub chunks: VecDeque<IsoChunk>,
    pub next_load_id: i16,
}

impl ChunkPool for ChunkStore {
    fn get_from_pool(&mut self) -> Result<IsoChunk, String> {
        let mut c = self
            .chunks
            .pop_front()
            .unwrap_or_else(|| IsoChunk::new(0, 0));
        assign_load_id(&mut c, &mut self.next_load_id)?;
        Ok(c)
    }
    fn add_to_store(&mut self, chunk: IsoChunk) {
        self.chunks.push_back(chunk);
    }
}

/// The cell load's statics: a polled chunk leaves its slot in `chunks` (nothing refers to it any more), a stored
/// chunk takes a new slot.
impl ChunkPool for ChunkStatics {
    fn get_from_pool(&mut self) -> Result<IsoChunk, String> {
        let mut c = match self.chunk_store.pop_front() {
            Some(h) => std::mem::replace(&mut self.chunks[h], IsoChunk::new(0, 0)),
            None => IsoChunk::new(0, 0),
        };
        assign_load_id(&mut c, &mut self.next_load_id)?;
        Ok(c)
    }
    fn add_to_store(&mut self, chunk: IsoChunk) {
        self.chunks.push(chunk);
        if !self.store_chunk(self.chunks.len() - 1) {
            self.chunks.pop();
        }
    }
}

/// zombie.iso.IsoChunk.resetForStore, for the fields this port's IsoChunk has: no squares, levels 0..0, no save
/// data (blood splats, blending, attachments, generators, spawned rooms), `wx`/`wy` 0, not loaded, no
/// `addZombies`, load id -1, no chunk map refs, job type None. `erosion = null` becomes an empty erosion chunk.
pub fn reset_for_store(chunk: &mut IsoChunk) {
    *chunk = IsoChunk::new(0, 0);
}

/// What `IsoChunk.LoadChunk` reads from the running game's globals.
pub struct ChunkLoadContext<'a, R: JavaRandom> {
    /// `IsoSpriteManager.instance`
    pub sprites: &'a mut IsoSpriteManager,
    pub alias: &'a TilePropertyAliasMap,
    /// `CellLoader.glassRemovedWindowSpriteMap` / `smashedWindowSpriteMap` (IsoWorld.loadedTileDefinitions)
    pub glass_removed_window_sprite_map: &'a HashMap<SpriteRef, SpriteRef>,
    pub smashed_window_sprite_map: &'a HashMap<SpriteRef, SpriteRef>,
    /// `WorldDictionary`
    pub dictionary: &'a DictionaryData,
    /// `InventoryItemFactory` / `ScriptManager` as the chunk save's objects use them
    pub items: &'a dyn ItemFactory,
    /// `IsoWorld.instance.metaGrid`
    pub meta_grid: &'a mut IsoMetaGrid,
    /// `Rand` (RandStandard)
    pub rand: &'a mut RandAbstract<R>,
    /// The save's folder: ChunkMapFilenames.getFilename is `<save>/map/<wx>/<wy>.bin`
    pub save_dir: &'a Path,
    /// IsoChunkMap.chunkStore and IsoChunk.nextLoadID (LoadBrandNew's three neighbours come from the pool and go back
    /// to the store after `resetForStore`)
    pub chunk_store: &'a mut dyn ChunkPool,
    /// ExceptionLogger.logException lines (and CellLoader's placement errors)
    pub logged: &'a mut Vec<String>,
    /// `SandboxOptions.instance.lockedHouses.getValue()`
    pub locked_houses: i32,
    /// `Core.addZombieOnCellLoad` (false in the Tutorial and LastStand game modes)
    pub add_zombie_on_cell_load: bool,
    /// `IsoChunk.doWorldgen` / `IsoChunk.doForaging` (static, true; only GameServer turns them off)
    pub do_worldgen: bool,
    pub do_foraging: bool,
    /// The game's `media` folder (the basement layouts)
    pub media: &'a Path,
    /// `Basements.getInstance().basementPlacements`
    pub basement_placements: &'a [BasementPlacement],
    /// The lotpack CellLoader read last (kept between chunks, as the original keeps the file open)
    pub lotpack_cache: &'a mut Option<(PathBuf, Vec<u8>)>,
    /// Tile names with no sprite definition (CellLoader's "Missing tile definition")
    pub missing_tiles: Vec<String>,
    /// Members the load reached that are not ported (each once)
    pub not_ported: Vec<&'static str>,
    /// Chunk files this port's reader could not read for a gap of its own ("Error loading chunk wx,wy: ... is not
    /// ported"); such a chunk is then blammed and made brand new, as after an exception of the original
    pub gaps: Vec<String>,
}

impl<R: JavaRandom> ChunkLoadContext<'_, R> {
    fn not_ported(&mut self, m: &'static str) {
        if !self.not_ported.contains(&m) {
            self.not_ported.push(m);
        }
    }

    /// zombie.iso.ChunkMapFilenames.getFilename
    fn filename(&self, wx: i32, wy: i32) -> PathBuf {
        self.save_dir
            .join("map")
            .join(wx.to_string())
            .join(format!("{wy}.bin"))
    }
}

/// zombie.iso.IsoChunk.LoadChunk (fromServer null, single player): `LoadOrCreate`; a chunk that did not load gets
/// `ChunkChecksum.setChecksum(wx, wy, 0)` (a cache only the network code reads: nothing to keep here), `Blam` and
/// `LoadBrandNew`. `false` only if the brand-new load fails (an exception of the original).
pub fn load_chunk<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    chunk: &mut IsoChunk,
    wx: i32,
    wy: i32,
) -> bool {
    // IsoChunk.blam: false on a pooled or new chunk (resetForStore and the constructor clear it)
    let mut loaded = load_or_create(ctx, chunk, wx, wy, false);
    if !loaded {
        blam(chunk);
        loaded = load_brand_new(ctx, chunk, wx, wy);
    }
    loaded
}

/// zombie.iso.IsoChunk.Blam: the squares of levels 0 to `maxLevel - 1` are cleared (as written: level `maxLevel`
/// and the levels below 0 keep theirs), then `blam = true` (the caller's flag; this IsoChunk has no field for it).
pub fn blam(chunk: &mut IsoChunk) {
    for z in 0..chunk.get_max_level() {
        for x in 0..8 {
            for y in 0..8 {
                chunk.set_square(x, y, z, None);
            }
        }
    }
}

/// zombie.iso.IsoChunk.LoadOrCreate with no buffer: the save's file when it exists (and the chunk is not blammed),
/// else LoadBrandNew; then `genForaging` when `doForaging` (NOT PORTED).
fn load_or_create<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    chunk: &mut IsoChunk,
    wx: i32,
    wy: i32,
    blam: bool,
) -> bool {
    chunk.wx = wx;
    chunk.wy = wy;
    let in_file = ctx.filename(wx, wy);
    let loaded = if in_file.exists() && !blam {
        match load_from_disk(ctx, chunk, &in_file) {
            Ok(()) => true,
            Err(e) => {
                let line = format!("Error loading chunk {wx},{wy}: {e}");
                if e.contains("not ported") {
                    // a gap of this port's chunk reader, not an exception of the original: kept apart from the
                    // original's log; the chunk then takes the original's exception path
                    ctx.not_ported(
                        "iso.IsoChunk.LoadFromDiskOrBufferInternal (a part of this chunk)",
                    );
                    ctx.gaps.push(line);
                } else {
                    ctx.logged.push(line);
                }
                // BackupBlam: the error text and a copy of the file into <save>/blam/<wx>/ (not written)
                ctx.not_ported("iso.IsoChunk.BackupBlam");
                false
            }
        }
    } else {
        load_brand_new(ctx, chunk, wx, wy)
    };
    if ctx.do_foraging && loaded {
        ctx.not_ported("iso.worldgen.zones.ZoneGenerator.genForaging");
    }
    loaded
}

/// zombie.iso.IsoChunk.LoadFromDisk → LoadFromDiskOrBuffer(null): `SafeRead` of the file, then the chunk save
/// (`IsoChunk::load_from_buffer`, proven by the `chunksave` oracle). A "black chunk" (no square at (0,0,0) nor at
/// (7,7,0)) is read a second time, as the original does, and then thrown; the chunk keeps what that second read
/// left. An exception while reading leaves the chunk empty here (the original keeps the squares read so far).
fn load_from_disk<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    chunk: &mut IsoChunk,
    path: &Path,
) -> Result<(), String> {
    let (wx, wy) = (chunk.wx, chunk.wy);
    let data = std::fs::read(path).map_err(|e| format!("java.io.IOException: {e}"))?;
    let read = |ctx: &mut ChunkLoadContext<'_, R>| {
        // IsoLot.InfoHeaders.containsKey(ChunkMapFilenames.getHeader(wx * 8 / 256, wy * 8 / 256))
        let has_lot_header = ctx
            .meta_grid
            .get_header(wx * 8 / 256, wy * 8 / 256)
            .is_some();
        let mut sctx = SaveLoadContext {
            sprites: &mut *ctx.sprites,
            alias: ctx.alias,
            dictionary: ctx.dictionary,
            items: ctx.items,
            meta_grid: &mut *ctx.meta_grid,
            rand: &mut *ctx.rand,
            has_lot_header,
        };
        IsoChunk::load_from_buffer(&data, wx, wy, &mut sctx)
    };
    let mut ch = read(ctx)?;
    let black = ch.get_grid_square(0, 0, 0).is_none() && ch.get_grid_square(7, 7, 0).is_none();
    if black {
        ch = read(ctx)?;
    }
    take_loaded(chunk, ch);
    if black {
        return Err(format!("java.lang.RuntimeException: black chunk {wx},{wy}"));
    }
    Ok(())
}

/// The chunk the reader built becomes the job's chunk: its squares, levels, save data and erosion; the job's
/// identity (load id, chunk map refs, job type, loaded, addZombies) stays, as on the original's `this`.
fn take_loaded(chunk: &mut IsoChunk, mut ch: IsoChunk) {
    ch.load_id = chunk.load_id;
    ch.refs = std::mem::take(&mut chunk.refs);
    ch.job_type = chunk.job_type;
    ch.loaded = chunk.loaded;
    ch.population_new = chunk.population_new;
    *chunk = ch;
}

/// zombie.iso.IsoChunk.LoadBrandNew: the 2x2 block of chunks from `WorldGenUtils.getCornerOfGeneration` (x-major)
/// is filled by `CellLoader.LoadCellBinaryChunk` (this chunk, and three from the pool), world generation runs over
/// the block (NOT PORTED), `Basements.onNewChunkLoaded`, `addZombies` from `Core.addZombieOnCellLoad`, and the three
/// neighbours go back to the chunk store after `resetForStore`. Always true, unless the pool throws.
pub fn load_brand_new<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    chunk: &mut IsoChunk,
    wx: i32,
    wy: i32,
) -> bool {
    chunk.wx = wx;
    chunk.wy = wy;
    let wx_t = get_corner_of_generation(wx);
    let wy_t = get_corner_of_generation(wy);
    let mut neighbours = Vec::new();
    for i in wx_t..wx_t + 2 {
        for j in wy_t..wy_t + 2 {
            if i == wx && j == wy {
                load_cell_binary_chunk(ctx, i, j, chunk);
                chunk.wx = i;
                chunk.wy = j;
            } else {
                let mut c = match ctx.chunk_store.get_from_pool() {
                    Ok(c) => c,
                    Err(e) => {
                        ctx.logged.push(e);
                        return false;
                    }
                };
                load_cell_binary_chunk(ctx, i, j, &mut c);
                c.wx = i;
                c.wy = j;
                neighbours.push(c);
            }
        }
    }
    if ctx.do_worldgen {
        // IsoWorld.instance.getWgChunk().generateChunks(chunks) over the 2x2 block
        ctx.not_ported("iso.worldgen.WorldGenChunk.generateChunks");
    }
    basements_on_new_chunk_loaded(ctx, chunk);
    // !GameClient.client && Core.addZombieOnCellLoad
    if ctx.add_zombie_on_cell_load {
        chunk.population_new = true;
    }
    for mut c in neighbours {
        reset_for_store(&mut c);
        ctx.chunk_store.add_to_store(c);
    }
    true
}

/// zombie.iso.worldgen.WorldGenUtils.getCornerOfGeneration: `Math.floorDiv(b, 2) * 2`
pub fn get_corner_of_generation(b: i32) -> i32 {
    b.div_euclid(2) * 2
}

/// zombie.iso.CellLoader.LoadCellBinaryChunk(IsoCell, int, int, IsoChunk) (its answer is not read by LoadBrandNew),
/// through `cell_loader::load_cell_binary_chunk` (proven by the `chunkobjects` oracle).
fn load_cell_binary_chunk<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    wx: i32,
    wy: i32,
    chunk: &mut IsoChunk,
) {
    let mut errors = Vec::new();
    with_cell_loader(ctx, |lctx| {
        cell_loader::load_cell_binary_chunk(lctx, wx, wy, chunk, &mut errors)
    });
    ctx.logged.extend(errors);
}

/// `f` over CellLoader's view of the same globals
fn with_cell_loader<R: JavaRandom, T>(
    ctx: &mut ChunkLoadContext<'_, R>,
    f: impl FnOnce(&mut LoadContext<'_, R>) -> T,
) -> T {
    let mut lctx = LoadContext {
        sprites: &mut *ctx.sprites,
        alias: ctx.alias,
        glass_removed_window_sprite_map: ctx.glass_removed_window_sprite_map,
        smashed_window_sprite_map: ctx.smashed_window_sprite_map,
        meta_grid: &mut *ctx.meta_grid,
        rand: &mut *ctx.rand,
        locked_houses: ctx.locked_houses,
        missing_tiles: std::mem::take(&mut ctx.missing_tiles),
        lotpack_cache: ctx.lotpack_cache.take(),
    };
    let r = f(&mut lctx);
    ctx.missing_tiles = std::mem::take(&mut lctx.missing_tiles);
    *ctx.lotpack_cache = lctx.lotpack_cache.take();
    r
}

/// zombie.basements.Basements.onNewChunkLoaded (`new_map_binary_file::on_new_chunk_loaded`)
fn basements_on_new_chunk_loaded<R: JavaRandom>(
    ctx: &mut ChunkLoadContext<'_, R>,
    chunk: &mut IsoChunk,
) {
    let (media, placements) = (ctx.media, ctx.basement_placements);
    let errors = with_cell_loader(ctx, |lctx| {
        new_map_binary_file::on_new_chunk_loaded(lctx, media, placements, chunk)
    });
    ctx.logged.extend(errors);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_of_generation_floors_towards_negative() {
        // Math.floorDiv(b, 2) * 2
        assert_eq!(get_corner_of_generation(5), 4);
        assert_eq!(get_corner_of_generation(4), 4);
        assert_eq!(get_corner_of_generation(-1), -2);
        assert_eq!(get_corner_of_generation(-2), -2);
    }

    #[test]
    fn pool_assigns_load_ids_and_wraps() {
        let mut store = ChunkStore {
            next_load_id: 32766,
            ..Default::default()
        };
        let a = store.get_from_pool().expect("new chunk");
        assert_eq!(a.load_id, 32766);
        // nextLoadID == 32767 goes back to 0
        assert_eq!(store.next_load_id, 0);
        let mut b = store.get_from_pool().expect("new chunk");
        assert_eq!(b.load_id, 0);
        // a chunk that kept its id is refused, as assignLoadID throws
        store.add_to_store(b.clone());
        assert!(store.get_from_pool().is_err());
        reset_for_store(&mut b);
        store.add_to_store(b);
        assert_eq!(store.get_from_pool().expect("reset chunk").load_id, 1);
    }
}
