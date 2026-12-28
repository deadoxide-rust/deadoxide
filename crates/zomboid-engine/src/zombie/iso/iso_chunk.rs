use std::collections::BTreeMap;
use std::sync::Arc;

use super::chunk_save::ChunkSave;
use super::iso_grid_square::{GetSquare, IsoGridSquare};
use super::iso_meta_grid::IsoMetaGrid;
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::erosion::erosion_data;

/// zombie.iso.IsoChunk: an 8x8 column of squares over all levels. So far the square storage the map loader fills.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct IsoChunk {
    pub wx: i32,
    pub wy: i32,
    min_level: i32,
    max_level: i32,
    /// level -> 64 squares (`x + y * 8`). The copies of a chunk (the World Streamer's, the window's, the view's) share the
    /// squares that are equal; a square is copied when one of them changes it.
    squares: BTreeMap<i32, Vec<Option<Arc<IsoGridSquare>>>>,
    /// What a chunk save carried beyond the squares (`None` for chunks made from the map).
    pub save: Option<Box<ChunkSave>>,
    /// zombie.iso.IsoChunk.erosion (`getErosionData`): the erosion state of the chunk.
    pub erosion: erosion_data::Chunk,
    /// zombie.iso.IsoChunk.loaded: set by `ServerMap.ServerCell.RecalcAll2` once the cell's squares are in place.
    pub loaded: bool,
    /// IsoChunk.isNewChunk / addZombies: true for brand-new map generation,
    /// independent of whether worldgen has initialized save metadata.
    pub population_new: bool,
    /// zombie.iso.IsoChunk.loadId: -1 until `assignLoadID` (IsoChunk::new sets -1)
    pub load_id: i16,
    /// zombie.iso.IsoChunk.refs: the chunk maps holding the chunk, by player index (one IsoCell at a time)
    pub refs: Vec<i32>,
    /// zombie.iso.IsoChunk.jobType
    pub job_type: JobType,
    /// zombie.iso.IsoChunk.adjacentChunkLoadedCounter: how many neighbouring chunks have finished loading
    /// (`checkAdjacentChunks`); the cutaway data of the chunk is rebuilt when it changes.
    pub adjacent_chunk_loaded_counter: i32,
    /// zombie.iso.IsoChunk.generatorsTouchingThisChunk of a chunk without `save` (one with it keeps them there)
    generators: Vec<(i32, i32, i32)>,
    /// zombie.iso.IsoChunk.vehicles as AddVehicles made them (the live ones are the main thread's)
    pub vehicles: Vec<crate::zombie::vehicles::spawned_vehicle::SpawnedVehicle>,
    /// The vehicle stories that became ready while this chunk joined (of this chunk or one near it), for the main thread
    pub ready_stories: Vec<crate::zombie::randomized_world::vehicle_story::ReadyStory>,
}

/// IsoGenerator's static ranges, from the sandbox options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeneratorRange {
    /// generatorRadius
    pub radius: i32,
    /// generatorVerticalPowerRange
    pub vertical: i32,
}

impl GeneratorRange {
    /// zombie.iso.objects.IsoGenerator.getMinAffectedLevel, getMaxAffectedLevel
    pub fn levels(&self, z: i32) -> (i32, i32) {
        ((-32).max(z - self.vertical), 31.min(z + self.vertical))
    }
    /// The distance half of isPoweringSquare
    pub fn reaches(&self, at: (i32, i32, i32), (x, y, _): (i32, i32, i32)) -> bool {
        let (dx, dy) = ((at.0 - x) as f32, (at.1 - y) as f32);
        dx * dx + dy * dy <= (self.radius * self.radius) as f32
    }
    /// zombie.iso.objects.IsoGenerator.isPoweringSquare
    pub fn powers(&self, at: (i32, i32, i32), square: (i32, i32, i32)) -> bool {
        let (min_z, max_z) = self.levels(at.2);
        square.2 >= min_z && square.2 <= max_z && self.reaches(at, square)
    }
    /// zombie.iso.objects.IsoGenerator.touchesChunk
    pub fn touches_chunk(&self, at: (i32, i32, i32), (wx, wy): (i32, i32)) -> bool {
        let (min_x, min_y) = (wx * 8, wy * 8);
        at.0 - self.radius <= min_x + 7
            && at.0 + self.radius >= min_x
            && at.1 - self.radius <= min_y + 7
            && at.1 + self.radius >= min_y
    }
    /// The chunks setSurroundingElectricity visits, in its order
    pub fn chunks(self, at: (i32, i32, i32)) -> impl Iterator<Item = (i32, i32)> {
        let (cx, cy) = (at.0.div_euclid(8), at.1.div_euclid(8));
        let n = self.radius / 8 + 1;
        (-n..=n)
            .flat_map(move |dy| (-n..=n).map(move |dx| (cx + dx, cy + dy)))
            .filter(move |c| self.touches_chunk(at, *c))
    }
}

/// zombie.iso.IsoChunk.JobType
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum JobType {
    #[default]
    None,
    Convert,
    SoftReset,
}

impl IsoChunk {
    pub fn new(wx: i32, wy: i32) -> Self {
        IsoChunk {
            wx,
            wy,
            erosion: erosion_data::Chunk::new(),
            load_id: -1,
            ..Default::default()
        }
    }
    /// zombie.iso.IsoChunk.addGeneratorPos, removeGeneratorPos
    pub fn set_generator_pos(&mut self, at: (i32, i32, i32), on: bool) {
        let all = match self.save.as_mut() {
            Some(s) if on => s.generators_touching_this_chunk.get_or_insert_default(),
            Some(s) => match s.generators_touching_this_chunk.as_mut() {
                Some(all) => all,
                None => return,
            },
            None => &mut self.generators,
        };
        if !on {
            all.retain(|g| *g != at);
        } else if !all.contains(&at) {
            all.push(at);
        }
    }
    /// zombie.iso.IsoChunk.generatorsTouchingThisChunk
    pub fn generator_positions(&self) -> Vec<(i32, i32, i32)> {
        match self.save.as_ref() {
            Some(s) => s.generators_touching_this_chunk.clone().unwrap_or_default(),
            None => self.generators.clone(),
        }
    }
    /// zombie.iso.IsoChunk.isGeneratorPoweringSquare
    pub fn is_generator_powering_square(
        &self,
        square: (i32, i32, i32),
        range: GeneratorRange,
    ) -> bool {
        let all = match self.save.as_ref() {
            Some(s) => s.generators_touching_this_chunk.as_deref().unwrap_or(&[]),
            None => &self.generators,
        };
        all.iter().any(|g| range.powers(*g, square))
    }
    /// zombie.iso.IsoChunk.getMinLevel
    pub fn get_min_level(&self) -> i32 {
        self.min_level
    }
    /// zombie.iso.IsoChunk.getMaxLevel
    pub fn get_max_level(&self) -> i32 {
        self.max_level
    }
    /// zombie.iso.IsoChunk.setCache: `IsoWorld.instance.currentCell.setCacheChunk(this)` (`cell`: the current cell),
    /// which changes nothing in 42.21.0.
    pub fn set_cache(&self, cell: &mut super::iso_cell::IsoCell) {
        cell.set_cache_chunk(self);
    }
    /// zombie.iso.IsoChunk.getGridSquare: chunk-local x and y.
    pub fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        if !(0..8).contains(&x) || !(0..8).contains(&y) {
            return None;
        }
        self.squares.get(&z)?[(x + y * 8) as usize].as_deref()
    }
    pub fn get_grid_square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        if !(0..8).contains(&x) || !(0..8).contains(&y) {
            return None;
        }
        self.squares.get_mut(&z)?[(x + y * 8) as usize]
            .as_mut()
            .map(Arc::make_mut)
    }
    /// Run `change` on every square. A square that other copies of the chunk hold stays shared when nothing in it changes.
    pub fn change_squares(&mut self, mut change: impl FnMut(&mut IsoGridSquare)) {
        for sq in self.squares.values_mut().flatten().flatten() {
            if let Some(own) = Arc::get_mut(sq) {
                change(own);
                continue;
            }
            let mut copy = IsoGridSquare::clone(sq);
            change(&mut copy);
            if copy != **sq {
                *sq = Arc::new(copy);
            }
        }
    }
    /// Not in the original: gives back the unused room of the object lists (most squares hold one or two objects
    /// where the list took room for four). A square another copy of the chunk holds stays as it is.
    pub fn shrink_squares(&mut self) {
        for sq in self.squares.values_mut().flatten().flatten() {
            if let Some(own) = Arc::get_mut(sq) {
                own.objects.shrink_to_fit();
            }
        }
    }
    /// zombie.iso.IsoChunk.isValidLevel
    pub fn is_valid_level(&self, level: i32) -> bool {
        level >= self.min_level && level <= self.max_level
    }
    /// zombie.iso.IsoChunk.squaresIndexOfLevel
    pub fn squares_index_of_level(&self, world_square_z: i32) -> i32 {
        world_square_z - self.min_level
    }
    /// zombie.iso.IsoChunk.getSquaresForLevel: the 64 squares (`x + y * 8`) of a level of the chunk's range; a level
    /// outside the range is an ArrayIndexOutOfBoundsException in the original, an empty slice here.
    pub fn get_squares_for_level(&self, world_square_z: i32) -> &[Option<Arc<IsoGridSquare>>] {
        self.squares.get(&world_square_z).map_or(&[], Vec::as_slice)
    }
    /// zombie.iso.IsoChunk.setMinMaxLevel: levels outside the new range are dropped, new levels start empty.
    pub fn set_min_max_level(&mut self, min_level: i32, max_level: i32) {
        if min_level == self.min_level && max_level == self.max_level {
            return;
        }
        self.squares
            .retain(|z, _| (min_level..=max_level).contains(z));
        for z in min_level..=max_level {
            self.squares.entry(z).or_insert_with(|| vec![None; 64]);
        }
        self.min_level = min_level;
        self.max_level = max_level;
    }
    /// zombie.iso.IsoChunk.setSquare: also widens the chunk's level range to include `z`.
    pub fn set_square(&mut self, x: i32, y: i32, z: i32, square: Option<IsoGridSquare>) {
        self.min_level = self.min_level.min(z);
        self.max_level = self.max_level.max(z);
        for level in self.min_level..=self.max_level {
            self.squares.entry(level).or_insert_with(|| vec![None; 64]);
        }
        let loaded = self.loaded;
        if let Some(l) = self.squares.get_mut(&z) {
            l[(x + y * 8) as usize] = square.map(|mut sq| {
                sq.chunk_loaded = loaded;
                Arc::new(sq)
            });
        }
    }

    /// `chunk.loaded = true`: a square's `chunk.loaded` reads the same field, here `chunk_loaded`.
    pub fn mark_loaded(&mut self) {
        self.loaded = true;
        self.change_squares(|sq| sq.chunk_loaded = true);
    }

    /// The part of zombie.network.ServerMap.ServerCell.RecalcAll2 that marks a chunk loaded: `chunk.loaded = true`
    /// and `propertiesDirty = true` on every square.
    pub fn set_loaded(&mut self) {
        self.loaded = true;
        self.change_squares(|sq| {
            sq.chunk_loaded = true;
            sq.properties_dirty = true;
        });
    }
}

impl IsoChunk {
    /// zombie.iso.IsoChunk.assignRoom: a square without a room takes the id of the meta grid's room at its position
    /// (IsoGridSquare.setRoomID: a room id other than -1 unsets `exterior` and links the room,
    /// `IsoChunk.getRoom` = IsoMetaGrid.getRoomByID, which may create the room's building and draw `Rand`).
    fn assign_room(
        sq: &mut IsoGridSquare,
        meta_grid: &mut IsoMetaGrid,
        rand_next: &mut dyn FnMut(i32) -> i32,
    ) {
        if sq.room.is_none() {
            let room_id = meta_grid
                .get_room_at(sq.x, sq.y, sq.z)
                .map_or(-1, |r| meta_grid.room(r).id);
            sq.room_id = room_id;
            if room_id != -1 {
                sq.properties.unset(IsoFlagType::exterior);
                sq.room = meta_grid.get_room_by_id(room_id, rand_next);
            }
        }
    }

    /// zombie.iso.IsoChunk.ensureNotNull
    #[allow(clippy::too_many_arguments)]
    fn ensure_not_null(
        &mut self,
        lx: i32,
        ly: i32,
        z: i32,
        dx: i32,
        dy: i32,
        meta_grid: &mut IsoMetaGrid,
        rand_next: &mut dyn FnMut(i32) -> i32,
    ) {
        if lx + dx >= 0 && lx + dx < 8 && ly + dy >= 0 && ly + dy < 8 {
            let (x, y) = (lx + dx, ly + dy);
            if self.get_grid_square(x, y, z).is_none() {
                let mut sq = IsoGridSquare::new(self.wx * 8 + x, self.wy * 8 + y, z);
                Self::assign_room(&mut sq, meta_grid, rand_next);
                self.set_square(x, y, z, Some(sq));
            }
        }
    }

    /// zombie.iso.IsoChunk.ensureNotNull3x3: the square and its eight neighbours inside the chunk exist (DIRECTIONS
    /// is the eight directions in `IsoDirections` order).
    fn ensure_not_null_3x3(
        &mut self,
        lx: i32,
        ly: i32,
        z: i32,
        meta_grid: &mut IsoMetaGrid,
        rand_next: &mut dyn FnMut(i32) -> i32,
    ) {
        self.ensure_not_null(lx, ly, z, 0, 0, meta_grid, rand_next);
        for d in super::iso_directions::VALUES {
            self.ensure_not_null(lx, ly, z, d.dx(), d.dy(), meta_grid, rand_next);
        }
    }

    /// zombie.iso.IsoChunk.loadInWorldStreamerThread: the squares around objects exist, every square's properties
    /// are built (with the chunk not loaded, so no square is left dirty by them), the squares under a rain blocking
    /// tile get `haveRoof` (and lose `exterior`), `RecalcAllWithNeighbours(true, chunkGetter)` builds the properties
    /// of the squares that are still dirty (those `ensureNotNull` made after their level had been passed) and every
    /// square is marked dirty (`rand_next`: the `Rand` of a building that a new square's room creates). The same pass leaves each square's collide, path and vision matrices (the chunk getter
    /// sees only this chunk's squares, so the bits towards a neighbouring chunk stay as `getNew` made them; the
    /// border recalculation of `IsoChunk`'s main-thread pass is not part of this method).
    pub fn load_in_world_streamer_thread(
        &mut self,
        sm: &IsoSpriteManager,
        meta_grid: &mut IsoMetaGrid,
        alias: &TilePropertyAliasMap,
        rand_next: &mut dyn FnMut(i32) -> i32,
    ) {
        for z in self.min_level..=self.max_level {
            for y in 0..8 {
                for x in 0..8 {
                    if self.get_grid_square(x, y, z).is_none() && z == 0 {
                        let sq = IsoGridSquare::new(self.wx * 8 + x, self.wy * 8 + y, z);
                        self.set_square(x, y, z, Some(sq));
                    }
                    let Some(sq) = self.get_grid_square(x, y, z) else {
                        continue;
                    };
                    if !sq.objects.is_empty() {
                        self.ensure_not_null_3x3(x, y, z, meta_grid, rand_next);
                        let mut zz = z - 1;
                        while zz > self.min_level {
                            self.ensure_not_null_3x3(x, y, zz, meta_grid, rand_next);
                            zz -= 1;
                        }
                    }
                    if let Some(sq) = self.get_grid_square_mut(x, y, z) {
                        sq.recalc_properties(sm);
                    }
                }
            }
        }
        for y in 0..8 {
            for x in 0..8 {
                let mut z = self.max_level;
                while z > 0 {
                    if self
                        .get_grid_square(x, y, z)
                        .is_some_and(|s| s.has_rain_blocking_tile())
                    {
                        z -= 1;
                        while z >= self.min_level {
                            if let Some(sq) = self.get_grid_square_mut(x, y, z) {
                                if !sq.have_roof {
                                    sq.have_roof = true;
                                    sq.properties.unset(IsoFlagType::exterior);
                                }
                            }
                            z -= 1;
                        }
                        break;
                    }
                    z -= 1;
                }
            }
        }
        for z in self.min_level..=self.max_level {
            for y in 0..8 {
                for x in 0..8 {
                    if let Some(sq) = self.get_grid_square_mut(x, y, z) {
                        sq.recalc_properties_if_needed(sm);
                    }
                }
            }
        }
        // RecalcAllWithNeighbours(true, chunkGetter): every square's matrices from the squares of this chunk
        let mut matrices = Vec::new();
        {
            let getter = ChunkGetter(self);
            for z in self.min_level..=self.max_level {
                for y in 0..8 {
                    for x in 0..8 {
                        if let Some(sq) = self.get_grid_square(x, y, z) {
                            matrices.push((x, y, z, sq.calculate_matrices(alias, &getter)));
                        }
                    }
                }
            }
        }
        for (x, y, z, (c, p, v)) in matrices {
            if let Some(sq) = self.get_grid_square_mut(x, y, z) {
                sq.collide_matrix = c;
                sq.path_matrix = p;
                sq.vision_matrix = v;
            }
        }
        self.change_squares(|sq| sq.properties_dirty = true);
    }
}

/// zombie.iso.IsoChunk.ChunkGetter: the squares of one chunk by world coordinates, nothing outside it.
struct ChunkGetter<'a>(&'a IsoChunk);

impl GetSquare for ChunkGetter<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        let (lx, ly) = (x - self.0.wx * 8, y - self.0.wy * 8);
        if (0..8).contains(&lx) && (0..8).contains(&ly) && (-32..=31).contains(&z) {
            self.0.get_grid_square(lx, ly, z)
        } else {
            None
        }
    }
}
