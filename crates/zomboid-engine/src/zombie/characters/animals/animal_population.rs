//! The virtual animals of the map: zombie.characters.animals.AnimalPopulationManager, AnimalManagerWorker, AnimalCell,
//! AnimalChunk, AnimalZones and the updates of VirtualAnimalState, over the save's `apop` folder.
//!
//! Ownership restructured: one `AnimalPopulation` holds the singletons' fields and the animal zones; the cells are made
//! when first asked for (the original allocates the whole grid at once); what `AnimalManagerMain.fromWorker` puts in
//! the world waits in `to_main` for the live world (`live`), which places it before anything else runs.
//! The original walks the chunks of `updateVirtualAnimals` in the order of their identity hashes, which differs in every
//! run; here they go by coordinates.
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use super::animal_data::AnimalEnv;
use super::animal_gene::Rand;
use super::animal_tracks::AnimalTracks;
use super::animal_tracks_definitions::{get_random_track, AnimalTracksType, TracksDefs};
use super::animal_zone::{add_junctions_with_other_zone, AnimalZone};
use super::animal_zone_junction::AnimalZoneJunction;
use super::iso_animal::{AnimalDefs, IsoAnimal};
use super::migration_group_definitions::{
    generate_possible_animals, get_next_eat_time, get_next_sleep_time, init_value_from_def,
    MigrationDefs,
};
use super::virtual_animal::{VirtualAnimal, VirtualAnimalState};
use crate::java;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_meta_grid::{AnimalZoneRef, IsoMetaGrid};

const WORLD_VERSION: i32 = 253;

/// A virtual animal several lists may hold; compared by identity
pub type VirtualRef = Rc<RefCell<VirtualAnimal>>;

/// zombie.iso.worldgen.zones.ZoneGenerator.genAnimalsPath for a cell without animal zones: the zones to register, in
/// order (see `zone_generator.rs`); `animalPathChance` 1 gives none
pub trait AnimalPaths {
    fn gen_animals_path(&self, cell_x: i32, cell_y: i32) -> Result<Vec<AnimalZone>, String>;
}

/// What the population reads of the rest of the game in one call.
pub struct PopulationCx<'a> {
    pub rand: &'a mut Rand,
    pub defs: AnimalDefs<'a>,
    pub migration: &'a MigrationDefs,
    pub tracks: &'a TracksDefs,
    pub env: AnimalEnv,
    pub world_age_hours: f64,
    /// GameTime.getThirtyFPSMultiplier
    pub thirty_fps_multiplier: f32,
    /// SandboxOptions AnimalTrackChance
    pub track_chance: i32,
    pub paths: Option<&'a dyn AnimalPaths>,
}

/// The animal zones of the map as IsoMetaGrid holds them: the zones, `animalZoneHandler`, and of each cell its
/// `animalZones` and `animalZonesGenerated`.
#[derive(Clone, Debug, Default)]
pub struct AnimalZoneGrid {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub zones: Vec<AnimalZone>,
    handler: HashMap<(i64, i64), AnimalZoneRef>,
    cells: HashMap<(i32, i32), Vec<AnimalZoneRef>>,
    generated: BTreeSet<(i32, i32)>,
}

impl AnimalZoneGrid {
    /// The animal zones of a loaded meta grid
    pub fn of(grid: &IsoMetaGrid) -> Self {
        let mut z = AnimalZoneGrid {
            min_x: grid.min_x,
            min_y: grid.min_y,
            max_x: grid.max_x,
            max_y: grid.max_y,
            zones: grid.animal_zones.clone(),
            handler: grid.animal_zone_handler.clone(),
            ..AnimalZoneGrid::default()
        };
        for y in grid.min_y..=grid.max_y {
            for x in grid.min_x..=grid.max_x {
                let Some(cell) = grid.get_cell_data(x, y) else {
                    continue;
                };
                if !cell.animal_zones.is_empty() {
                    z.cells.insert((x, y), cell.animal_zones.clone());
                }
                if cell.animal_zones_generated {
                    z.generated.insert((x, y));
                }
            }
        }
        z
    }

    /// `animalZoneHandler`: a zone's id and the zone
    pub fn handler(&self) -> &HashMap<(i64, i64), AnimalZoneRef> {
        &self.handler
    }

    /// `animalZoneHandler.getZone(UUID)`
    pub fn get_zone(&self, id: (i64, i64)) -> Option<AnimalZoneRef> {
        self.handler.get(&id).copied().filter(|_| id != (0, 0))
    }

    pub fn zone(&self, r: AnimalZoneRef) -> &AnimalZone {
        &self.zones[r.0 as usize]
    }

    /// `IsoMetaCell.animalZones` of the cell
    pub fn in_cell(&self, x: i32, y: i32) -> &[AnimalZoneRef] {
        self.cells.get(&(x, y)).map_or(&[], Vec::as_slice)
    }

    /// The cells whose `animalZonesGenerated` is set, for `metagrid/metacell_X_Y.bin`
    pub fn generated_cells(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.generated.iter().copied()
    }

    /// zombie.iso.IsoMetaGrid.registerAnimalZone
    fn register(&mut self, zone: AnimalZone) {
        let r = AnimalZoneRef(self.zones.len() as u32);
        let z = &zone.zone;
        let cell_max_x = f64::from(z.x.wrapping_add(z.w) as f32 / 256.0).ceil() as i32;
        let cell_max_y = f64::from(z.y.wrapping_add(z.h) as f32 / 256.0).ceil() as i32;
        for y in z.y / 256..cell_max_y {
            for x in z.x / 256..cell_max_x {
                if (self.min_x..=self.max_x).contains(&x) && (self.min_y..=self.max_y).contains(&y)
                {
                    self.cells.entry((x, y)).or_default().push(r);
                }
            }
        }
        if let Some(id) = z.id {
            self.handler.insert(id, r);
        }
        self.zones.push(zone);
    }

    /// zombie.iso.IsoMetaGrid.saveAnimalZones: the "ZONE" magic, the world version, the string map (names, types and
    /// original names), the zones and their junctions. The original walks a HashMap of ids; here the zones go in the
    /// order they were registered. shortcut: the order of the string table is ours too, compare the zones, not the bytes
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let mut w = ByteBufferWriter::new();
        w.put_bytes(b"ZONE");
        w.put_int(WORLD_VERSION);
        let live: Vec<&AnimalZone> = self.zones.iter().filter(|z| z.zone.id.is_some()).collect();
        let mut strings: Vec<&str> = Vec::new();
        for z in &live {
            for s in [&z.zone.name, &z.zone.type_, &z.zone.original_name] {
                let s = s.as_deref().unwrap_or_default();
                if !strings.contains(&s) {
                    strings.push(s);
                }
            }
        }
        w.put_int(strings.len() as i32);
        for s in &strings {
            crate::java_nio::write_string(&mut w, Some(s));
        }
        let index = |s: &Option<String>| {
            let s = s.as_deref().unwrap_or_default();
            strings
                .iter()
                .position(|x| *x == s)
                .map_or(-1, |i| i as i16)
        };
        w.put_int(live.len() as i32);
        for z in &live {
            z.save(&mut w, &index);
        }
        let junctions = live.iter().flat_map(|z| z.junctions.iter().flatten());
        let junctions: Vec<&AnimalZoneJunction> = junctions.collect();
        w.put_int(junctions.len() as i32);
        for j in junctions {
            // AnimalZoneJunction.save
            w.put_int(j.point_index_self);
            w.put_int(j.point_index_other);
            for zone in [Some(j.zone_self), j.zone_other] {
                let id = zone.and_then(|z| self.zone(z).zone.id);
                let (most, least) = id.ok_or("java.lang.NullPointerException: AnimalZone.id")?;
                w.put_long(most);
                w.put_long(least);
            }
        }
        Ok(w.bytes().to_vec())
    }
}

/// zombie.characters.animals.AnimalChunk: the animals and the tracks of one chunk
#[derive(Debug, Default)]
pub struct AnimalChunk {
    pub animals: Vec<VirtualRef>,
    pub animal_tracks: Vec<Rc<AnimalTracks>>,
    tracks_update_timer: f32,
}

impl AnimalChunk {
    /// zombie.characters.animals.AnimalChunk.isEmpty
    fn is_empty(&self) -> bool {
        self.animals.is_empty() && self.animal_tracks.is_empty()
    }
    fn size(&self) -> usize {
        self.animals.len() + self.animal_tracks.len()
    }

    /// zombie.characters.animals.AnimalChunk.save(ByteBuffer, ArrayList)
    fn save(&self, output: &mut ByteBufferWriter, real: &[&VirtualAnimal], now_millis: i64) {
        output.put_short((self.animals.len() + real.len()) as i16);
        for animal in &self.animals {
            animal.borrow().save(output, now_millis);
        }
        for animal in real {
            animal.save(output, now_millis);
        }
        output.put_short(self.animal_tracks.len() as i16);
        for track in &self.animal_tracks {
            track.save(output);
        }
    }

    /// zombie.characters.animals.AnimalChunk.updateTracks: every 5000 frames of multiplier, the four day old ones go
    fn update_tracks(&mut self, cx: &PopulationCx) {
        if self.animal_tracks.is_empty() {
            return;
        }
        if self.tracks_update_timer <= 0.0 {
            self.tracks_update_timer = 5000.0;
            let now = cx.env.calendar_millis;
            self.animal_tracks.retain(|t| t.get_track_age_days(now) < 4);
        }
        self.tracks_update_timer -= cx.env.multiplier;
    }

    /// zombie.characters.animals.AnimalChunk.findAnimalByID
    pub fn find_animal_by_id(&self, id: f64) -> Option<&VirtualRef> {
        if id == 0.0 {
            return None;
        }
        self.animals.iter().find(|a| a.borrow().id == id)
    }
}

/// zombie.characters.animals.AnimalCell
#[derive(Default)]
pub struct AnimalCell {
    pub x: i32,
    pub y: i32,
    /// `chunks`, 32 x 32 (null until the cell is loaded)
    pub chunks: Vec<Option<AnimalChunk>>,
    pub loaded: bool,
    data_changed: bool,
    /// The chunks of `loadedChunks` that are set, in chunk coordinates of the world
    loaded_chunks: BTreeSet<(i32, i32)>,
    save_real_animal_hack: Vec<VirtualAnimal>,
    added_junctions: bool,
}

impl AnimalCell {
    /// The index of a square's chunk (`getOrCreateChunkFromSquarePos`, `getChunkFromSquarePos`)
    fn index_of_square(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (x - self.x * 256, y - self.y * 256);
        let inside = (0..256).contains(&x) && (0..256).contains(&y);
        (self.loaded && inside).then(|| (x / 8 + y / 8 * 32) as usize)
    }
}

/// zombie.characters.animals.AnimalPopulationManager and the singletons under it
#[derive(Default)]
pub struct AnimalPopulation {
    pub min_x: i32,
    pub min_y: i32,
    pub width: i32,
    pub height: i32,
    pub zones: AnimalZoneGrid,
    cells: HashMap<(i32, i32), AnimalCell>,
    /// AnimalManagerWorker.loadedCells
    loaded_cells: Vec<(i32, i32)>,
    /// AnimalZones.chunksWithTracks, by chunk coordinates
    chunks_with_tracks: BTreeSet<(i32, i32)>,
    /// The save's folder; `None` while nothing is saved (`Core.isNoSave`)
    pub save_dir: Option<PathBuf>,
    /// `IsoMetaGrid.cellsToSave`, those whose paths were generated
    metacells_to_save: BTreeSet<(i32, i32)>,
    /// What `AnimalManagerMain.fromWorker` has to put in the world, in order
    pub to_main: Vec<VirtualRef>,
    /// What the original logs (`ExceptionLogger`)
    pub log: Vec<String>,
    stopped: bool,
}

impl AnimalPopulation {
    /// zombie.characters.animals.AnimalPopulationManager.init and AnimalManagerWorker.init: the junctions of every cell,
    /// row by row, each with the neighbours already there
    pub fn new(zones: AnimalZoneGrid, save_dir: Option<PathBuf>) -> Self {
        let mut p = AnimalPopulation {
            min_x: zones.min_x,
            min_y: zones.min_y,
            width: zones.max_x - zones.min_x + 1,
            height: zones.max_y - zones.min_y + 1,
            save_dir,
            metacells_to_save: BTreeSet::new(),
            zones,
            ..AnimalPopulation::default()
        };
        let mut with_zones: Vec<(i32, i32)> = p.zones.cells.keys().copied().collect();
        with_zones.sort_by_key(|&(x, y)| (y, x));
        for (x, y) in with_zones {
            // a neighbour not allocated yet is null in the original: later cells join back to this one
            p.create_junctions(x, y, |nx, ny| (ny, nx) < (y, x));
        }
        p
    }

    /// zombie.characters.animals.AnimalManagerWorker.getCellFromCellPos: whether the grid has the cell
    fn in_grid(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x - self.min_x, y - self.min_y);
        x >= 0 && x < self.width && y >= 0 && y < self.height
    }

    fn cell_mut(&mut self, (x, y): (i32, i32)) -> &mut AnimalCell {
        self.cells.entry((x, y)).or_insert_with(|| AnimalCell {
            x,
            y,
            ..AnimalCell::default()
        })
    }

    /// zombie.characters.animals.AnimalManagerWorker.getCellFromSquarePos
    fn cell_of_square(&self, x: i32, y: i32) -> Option<(i32, i32)> {
        let (x, y) = (x - self.min_x * 256, y - self.min_y * 256);
        if x < 0 || y < 0 {
            return None;
        }
        let (cx, cy) = (x / 256, y / 256);
        (cx < self.width && cy < self.height).then_some((cx + self.min_x, cy + self.min_y))
    }

    /// zombie.characters.animals.AnimalZones.createJunctions; `allocated` tells which neighbours are not null
    fn create_junctions(&mut self, x: i32, y: i32, allocated: impl Fn(i32, i32) -> bool) {
        let cell = self.cell_mut((x, y));
        if cell.added_junctions {
            return;
        }
        cell.added_junctions = true;
        let mine = self.zones.in_cell(x, y).to_vec();
        let mut result = Ok(());
        for (i, &zone) in mine.iter().enumerate() {
            for &other in &mine[i + 1..] {
                if self.zones.zone(other).zone.is_polyline() {
                    let r = add_junctions_with_other_zone(&mut self.zones.zones, zone, other);
                    result = result.and(r);
                }
            }
        }
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (nx, ny) = (x + dx, y + dy);
                if (dx, dy) == (0, 0) || !self.in_grid(nx, ny) || !allocated(nx, ny) {
                    continue;
                }
                let theirs = self.zones.in_cell(nx, ny).to_vec();
                for &zone in &mine {
                    for &other in &theirs {
                        let r = add_junctions_with_other_zone(&mut self.zones.zones, zone, other);
                        result = result.and(r);
                    }
                }
            }
        }
        if let Err(e) = result {
            self.log.push(e);
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.allocCell(int, int): the junctions of a cell that got new zones
    fn alloc_cell(&mut self, x: i32, y: i32) {
        if self.in_grid(x, y) {
            self.cell_mut((x, y)).added_junctions = false;
            self.create_junctions(x, y, |_, _| true);
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.loadIfNeeded
    fn load_if_needed(&mut self, cell: (i32, i32), cx: &mut PopulationCx) {
        if !self.cell_mut(cell).loaded {
            self.load_cell(cell, cx);
            self.loaded_cells.push(cell);
        }
    }

    fn cell_file(&self, (x, y): (i32, i32)) -> Option<PathBuf> {
        let dir = self.save_dir.as_ref()?;
        Some(dir.join("apop").join(format!("apop_{x}_{y}.bin")))
    }

    /// zombie.characters.animals.AnimalCell.load: the cell's file, or its zones' first animals without one
    fn load_cell(&mut self, at: (i32, i32), cx: &mut PopulationCx) {
        let cell = self.cell_mut(at);
        cell.loaded = true;
        cell.chunks = (0..1024).map(|_| None).collect();
        self.check_animal_zones_generated(at, cx);
        let data = self.cell_file(at).map(std::fs::read);
        let read = match data {
            None => false,
            Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => false,
            Some(Err(e)) => {
                self.log.push(format!("apop_{}_{}.bin: {e}", at.0, at.1));
                false
            }
            Some(Ok(data)) => match self.load_cell_data(at, &data, cx) {
                Ok(()) => {
                    self.reattach_babies(at);
                    true
                }
                Err(e) => {
                    self.log.push(format!("apop_{}_{}.bin: {e}", at.0, at.1));
                    false
                }
            },
        };
        if !read {
            self.spawn_animals_in_cell(at, cx);
        }
    }

    /// zombie.iso.IsoMetaCell.checkAnimalZonesGenerated and what ZoneGenerator.genAnimalsPath does with its zones
    fn check_animal_zones_generated(&mut self, (x, y): (i32, i32), cx: &PopulationCx) {
        let Some(paths) = cx.paths else {
            return;
        };
        if !self.zones.generated.insert((x, y)) {
            return;
        }
        // genAnimalsPath's addCellToSave
        self.metacells_to_save.insert((x, y));
        if !self.zones.in_cell(x, y).is_empty() {
            return;
        }
        match paths.gen_animals_path(x, y) {
            Ok(zones) => {
                for zone in zones {
                    self.zones.register(zone);
                }
                if !self.zones.in_cell(x, y).is_empty() {
                    self.alloc_cell(x, y);
                }
            }
            Err(e) => self.log.push(format!("ZoneGenerator.genAnimalsPath: {e}")),
        }
    }

    /// zombie.characters.animals.AnimalCell.load(ByteBuffer) and AnimalChunk.load
    fn load_cell_data(
        &mut self,
        at: (i32, i32),
        data: &[u8],
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let mut input = ByteBuffer::wrap(data);
        let world_version = input.get_int()?;
        for i in 0..1024usize {
            let mut chunk = AnimalChunk::default();
            let count = input.get_short()?;
            for _ in 0..count {
                let mut animal = VirtualAnimal::load(
                    &mut input,
                    world_version,
                    |id| self.zones.get_zone(id).is_some(),
                    cx.defs,
                    &cx.env,
                    cx.rand,
                )?;
                init_value_from_def(&mut animal, cx.migration)?;
                chunk.animals.push(Rc::new(RefCell::new(animal)));
            }
            let count = input.get_short()?;
            for _ in 0..count {
                chunk
                    .animal_tracks
                    .push(Rc::new(AnimalTracks::load(&mut input)?));
            }
            if !chunk.is_empty() {
                self.chunks_with_tracks.insert(chunk_at(at, i));
                self.cell_mut(at).chunks[i] = Some(chunk);
            }
        }
        Ok(())
    }

    /// The `animalListToReattach` part of zombie.characters.animals.AnimalCell.load(String): the babies whose mother is
    /// in the same cell
    fn reattach_babies(&mut self, at: (i32, i32)) {
        let chunks = &self.cell_mut(at).chunks;
        let all = chunks.iter().flatten().flat_map(|c| &c.animals);
        let all: Vec<VirtualRef> = all.cloned().collect();
        let ids: BTreeSet<i32> = all
            .iter()
            .flat_map(|v| {
                v.borrow()
                    .animals
                    .iter()
                    .map(|a| a.animal_id)
                    .collect::<Vec<_>>()
            })
            .collect();
        for v in &all {
            for a in &mut v.borrow_mut().animals {
                if a.attach_back_to_mother > 0 && ids.contains(&a.attach_back_to_mother) {
                    a.mother = Some(a.attach_back_to_mother);
                }
            }
        }
    }

    /// zombie.characters.animals.AnimalZones.spawnAnimalsInCell
    fn spawn_animals_in_cell(&mut self, (x, y): (i32, i32), cx: &mut PopulationCx) {
        for zone in self.zones.in_cell(x, y).to_vec() {
            if let Err(e) = self.spawn_animals_on_zone(zone, cx) {
                self.log.push(e);
            }
        }
    }

    /// zombie.characters.animals.AnimalZones.spawnAnimalsOnZone
    fn spawn_animals_on_zone(
        &mut self,
        r: AnimalZoneRef,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let zone = &mut self.zones.zones[r.0 as usize];
        if zone.spawned_animals || !zone.spawn_animal {
            return Ok(());
        }
        zone.spawned_animals = true;
        if zone.action.as_deref() != Some("Follow") {
            return Ok(());
        }
        let zone = zone.clone();
        let mut pos = [0.0f32; 2];
        let t1 = cx.rand.next_float(0.0, 1.0);
        if !zone.get_point_on_polyline(t1, &mut pos) {
            return Ok(());
        }
        let mut animal = VirtualAnimal::new(cx.rand);
        [animal.x, animal.y] = pos;
        animal.zone = zone.zone.id.unwrap_or_default();
        generate_possible_animals(
            &mut animal,
            zone.animal_type.as_deref(),
            cx.migration,
            cx.defs,
            &cx.env,
            cx.rand,
        )?;
        init_value_from_def(&mut animal, cx.migration)?;
        if cx.track_chance > 1 {
            let mut random_tracks = cx.rand.next_range(6, 12);
            match cx.track_chance {
                2 => random_tracks = cx.rand.next_range(0, 2),
                3 => random_tracks = cx.rand.next_range(2, 4),
                4 => random_tracks = cx.rand.next_range(2, 7),
                5 => random_tracks = cx.rand.next_range(4, 10),
                _ => {}
            }
            for _ in 0..random_tracks {
                let kind = match cx.rand.next(3) {
                    0 => "poop",
                    1 => "brokentwigs",
                    _ => "footstep",
                };
                let hour_in_milli = 3_600_000 * i64::from(cx.rand.next_range(1, 5));
                let t2 = cx.rand.next_float(0.0, 1.0);
                zone.get_point_on_polyline(t2, &mut pos);
                self.add_track(&zone, t2, &mut animal, Some((pos, hour_in_milli)), kind, cx)?;
            }
            self.add_track(&zone, t1, &mut animal, None, "footstep", cx)?;
        }
        self.add_animal(Rc::new(RefCell::new(animal)), cx);
        Ok(())
    }

    /// zombie.characters.animals.AnimalZones.addTrack, both forms: at a point of the zone some hours ago, or near the
    /// animal now
    fn add_track(
        &mut self,
        zone: &AnimalZone,
        t: f32,
        animal: &mut VirtualAnimal,
        at: Option<([f32; 2], i64)>,
        kind: &str,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        zone.get_direction_on_polyline(t, &mut animal.forward_direction);
        if !animal.move_forward_on_zone {
            animal.forward_direction = animal.forward_direction.map(|v: f32| -v);
        }
        let Some(def) = animal
            .migration_group
            .as_deref()
            .and_then(|g| cx.tracks.get(g))
        else {
            return Ok(());
        };
        let kind = def.tracks.as_ref().and_then(|t| t.0.get(kind));
        let now = cx.env.calendar_millis;
        let track = match at {
            Some(([x, y], minus)) => {
                let at = (pz_math::fastfloor(x), pz_math::fastfloor(y));
                AnimalTracks::add_animal_track_at_pos(animal, at, kind, now, minus)?
            }
            None => AnimalTracks::add_animal_track(animal, kind, now, cx.rand)?,
        };
        let (x, y) = (track.x as f32, track.y as f32);
        if let Some((cell, index)) = self.get_or_create_animal_chunk(x, y, cx) {
            self.push_track(cell, index, track);
        }
        Ok(())
    }

    /// `chunk.animalTracks.add(track)`, and the chunk into `chunksWithTracks` when it is its first
    fn push_track(&mut self, cell: (i32, i32), index: usize, track: AnimalTracks) {
        let chunk = self.chunk_mut(cell, index);
        chunk.animal_tracks.push(Rc::new(track));
        if chunk.size() == 1 {
            self.chunks_with_tracks.insert(chunk_at(cell, index));
        }
    }

    /// zombie.characters.animals.AnimalCell.getOrCreateChunk
    fn chunk_mut(&mut self, cell: (i32, i32), index: usize) -> &mut AnimalChunk {
        self.cell_mut(cell).chunks[index].get_or_insert_with(AnimalChunk::default)
    }

    /// zombie.characters.animals.AnimalManagerWorker.getOrCreateAnimalChunk: its cell and its index there
    fn get_or_create_animal_chunk(
        &mut self,
        x: f32,
        y: f32,
        cx: &mut PopulationCx,
    ) -> Option<((i32, i32), usize)> {
        let (x, y) = (pz_math::fastfloor(x), pz_math::fastfloor(y));
        let cell = self.cell_of_square(x, y)?;
        self.load_if_needed(cell, cx);
        let index = self.cell_mut(cell).index_of_square(x, y)?;
        self.chunk_mut(cell, index);
        Some((cell, index))
    }

    /// zombie.characters.animals.AnimalManagerWorker.getAnimalChunk
    pub fn get_animal_chunk(
        &mut self,
        x: f32,
        y: f32,
        cx: &mut PopulationCx,
    ) -> Option<&mut AnimalChunk> {
        let (x, y) = (pz_math::fastfloor(x), pz_math::fastfloor(y));
        let cell = self.cell_of_square(x, y)?;
        self.load_if_needed(cell, cx);
        let cell = self.cell_mut(cell);
        let index = cell.index_of_square(x, y)?;
        cell.chunks[index].as_mut()
    }

    /// zombie.characters.animals.AnimalCell.releaseChunkIfEmpty
    fn release_chunk_if_empty(&mut self, cell: (i32, i32), index: usize) {
        let slot = &mut self.cell_mut(cell).chunks;
        if slot
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(AnimalChunk::is_empty)
        {
            slot[index] = None;
            self.chunks_with_tracks.remove(&chunk_at(cell, index));
        }
    }

    /// zombie.characters.animals.AnimalPopulationManager.addChunkToWorld (AnimalManagerWorker.loadChunk): the chunk's
    /// virtual animals go to `to_main`
    pub fn load_chunk(&mut self, x: i32, y: i32, cx: &mut PopulationCx) {
        let Some(at) = self.cell_of_square(x * 8, y * 8) else {
            return;
        };
        self.cell_mut(at).loaded_chunks.insert((x, y));
        self.load_if_needed(at, cx);
        let cell = self.cell_mut(at);
        let index = (x - at.0 * 32) + (y - at.1 * 32) * 32;
        if let Some(chunk) = &mut cell.chunks[index as usize] {
            let mut animals = std::mem::take(&mut chunk.animals);
            cell.data_changed = true;
            self.to_main.append(&mut animals);
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.unloadChunk. The rest of AnimalPopulationManager.removeChunkFromWorld,
    /// the real animals of the chunk, is the live world's: it gives each to `add_real_animal`.
    pub fn unload_chunk(&mut self, x: i32, y: i32) {
        if self.stopped {
            return;
        }
        if let Some(cell) = self.cell_of_square(x * 8, y * 8) {
            self.cell_mut(cell).loaded_chunks.remove(&(x, y));
        }
    }

    /// zombie.characters.animals.AnimalPopulationManager.n_addAnimal
    pub fn add_real_animal(
        &mut self,
        animal: IsoAnimal,
        forward: [f32; 2],
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let mut v = VirtualAnimal::of_real(animal, forward, cx.rand);
        init_value_from_def(&mut v, cx.migration)?;
        self.add_animal(Rc::new(RefCell::new(v)), cx);
        Ok(())
    }

    /// zombie.characters.animals.AnimalManagerWorker.addAnimal: into its chunk, or into the group of the same id there
    pub fn add_animal(&mut self, animal: VirtualRef, cx: &mut PopulationCx) {
        let (x, y) = (animal.borrow().x, animal.borrow().y);
        let Some((cell, index)) = self.get_or_create_animal_chunk(x, y, cx) else {
            return;
        };
        let id = animal.borrow().id;
        let chunk = self.chunk_mut(cell, index);
        match chunk.find_animal_by_id(id).cloned() {
            Some(there) if Rc::ptr_eq(&there, &animal) => return,
            Some(there) => {
                let mut there = there.borrow_mut();
                let mut errors = 0;
                let mut new = std::mem::take(&mut animal.borrow_mut().animals);
                new.retain(|a| {
                    let known = there.find_animal_by_id(a.animal_id).is_some();
                    errors += usize::from(known);
                    !known
                });
                there.animals.append(&mut new);
                let line = "Trying to add an animal with an existing IsoAnimal.animalID.";
                self.log
                    .extend(std::iter::repeat_n(line.to_string(), errors));
            }
            None => {
                chunk.animals.push(animal);
                if chunk.size() == 1 {
                    self.chunks_with_tracks.insert(chunk_at(cell, index));
                }
            }
        }
        self.cell_mut(cell).data_changed = true;
    }

    /// zombie.characters.animals.AnimalManagerWorker.removeFromWorld: `last_cell` is `getLastCellSavedToX/Y`
    pub fn remove_from_world(&mut self, last_cell: Option<(i32, i32)>, cx: &mut PopulationCx) {
        if let Some((x, y)) = last_cell.filter(|&(x, y)| self.in_grid(x, y)) {
            self.load_if_needed((x, y), cx);
            self.cell_mut((x, y)).data_changed = true;
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.removeFromChunk
    fn remove_from_chunk(&mut self, animal: &VirtualRef, cx: &mut PopulationCx) {
        let (x, y) = {
            let a = animal.borrow();
            (pz_math::fastfloor(a.x), pz_math::fastfloor(a.y))
        };
        let Some(at) = self.cell_of_square(x, y) else {
            return;
        };
        self.load_if_needed(at, cx);
        let cell = self.cell_mut(at);
        let Some(index) = cell.index_of_square(x, y) else {
            return;
        };
        let Some(chunk) = &mut cell.chunks[index] else {
            return;
        };
        let last = chunk.size() == 1;
        if let Some(i) = chunk.animals.iter().position(|a| Rc::ptr_eq(a, animal)) {
            chunk.animals.remove(i);
        }
        if last {
            self.chunks_with_tracks.remove(&chunk_at(at, index));
        }
        self.release_chunk_if_empty(at, index);
    }

    /// zombie.characters.animals.AnimalManagerWorker.moveAnimal: onto a loaded chunk it becomes real
    fn move_animal(&mut self, animal: &VirtualRef, x: f32, y: f32, cx: &mut PopulationCx) {
        self.remove_from_chunk(animal, cx);
        {
            let mut a = animal.borrow_mut();
            (a.x, a.y) = (x, y);
        }
        if self.is_chunk_loaded_world_pos(pz_math::fastfloor(x), pz_math::fastfloor(y)) {
            animal.borrow_mut().removed = true;
            self.to_main.push(animal.clone());
        } else {
            self.add_animal(animal.clone(), cx);
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.isChunkLoadedWorldPos
    fn is_chunk_loaded_world_pos(&self, x: i32, y: i32) -> bool {
        let cell = self.cell_of_square(x, y).and_then(|c| self.cells.get(&c));
        cell.is_some_and(|c| {
            c.loaded_chunks
                .contains(&(x.div_euclid(8), y.div_euclid(8)))
        })
    }

    /// The zones zombie.characters.animals.AnimalZones.getClosestZone and getClosestZoneDist look at, with the distance
    /// of each from the point
    fn closest(
        &self,
        x: f32,
        y: f32,
        action: Option<&str>,
    ) -> Option<(f32, Option<AnimalZoneRef>)> {
        let (cx, cy) = self.cell_of_square(x as i32, y as i32)?;
        let mut pos = [0.0f32; 2];
        let mut closest = (f32::MAX, None);
        for &r in self.zones.in_cell(cx, cy) {
            let zone = self.zones.zone(r);
            if action.is_some() && action != zone.action.as_deref() {
                continue;
            }
            let t = zone.get_closest_point_on_polyline(x, y, &mut pos);
            // a NaN (a path of one point) goes on, as the original's `!(t < 0)`
            if t < 0.0 {
                continue;
            }
            let (dx, dy) = (x - pos[0], y - pos[1]);
            let dist = f64::from(dx * dx + dy * dy).sqrt() as f32;
            if dist < closest.0 {
                closest = (dist, Some(r));
            }
        }
        Some(closest)
    }

    /// zombie.characters.animals.AnimalZones.getClosestZone
    pub fn get_closest_zone(&self, x: f32, y: f32, action: Option<&str>) -> Option<AnimalZoneRef> {
        self.closest(x, y, action)?.1
    }

    /// zombie.characters.animals.AnimalZones.getClosestZoneDist: -1 outside the grid. A cell of the grid without data
    /// (-1 in the original) has no zones here either: it counts as outside.
    pub fn get_closest_zone_dist(&self, x: f32, y: f32) -> f32 {
        match self.closest(x, y, None) {
            Some((dist, _)) => dist,
            None => -1.0,
        }
    }

    /// zombie.characters.animals.AnimalZones.getClosestJunction
    pub fn get_closest_junction(&self, x: i32, y: i32) -> Option<AnimalZoneJunction> {
        let zone = self
            .zones
            .zone(self.get_closest_zone(x as f32, y as f32, None)?);
        let junctions = zone.junctions.as_ref()?;
        let mut result = *junctions.first()?;
        let mut previous_dist = 100.0;
        for j in junctions {
            let [jx, jy] = self.junction_square(j);
            let (dx, dy) = (jx.wrapping_sub(x), jy.wrapping_sub(y));
            let square = dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx));
            let dist = f64::from(square).sqrt();
            if dist < previous_dist && dist < 30.0 {
                previous_dist = dist;
                result = *j;
            }
        }
        Some(result)
    }

    /// zombie.characters.animals.AnimalZoneJunction.getX, getY
    pub fn junction_square(&self, j: &AnimalZoneJunction) -> [i32; 2] {
        let points = &self.zones.zone(j.zone_self).zone.points;
        let at = |i: i32| points.get(i as usize).copied().unwrap_or_default();
        [at(j.point_index_self * 2), at(j.point_index_self * 2 + 1)]
    }

    /// zombie.characters.animals.AnimalZones.updateVirtualAnimals
    pub fn update_virtual_animals(&mut self, cx: &mut PopulationCx) {
        let chunks: Vec<(i32, i32)> = self.chunks_with_tracks.iter().copied().collect();
        let mut done: Vec<*const RefCell<VirtualAnimal>> = Vec::new();
        for (x, y) in chunks {
            let Some(at) = self.cell_of_square(x * 8, y * 8) else {
                continue;
            };
            let index = ((x - at.0 * 32) + (y - at.1 * 32) * 32) as usize;
            let slot = self.cell_mut(at).chunks.get_mut(index);
            let Some(chunk) = slot.and_then(Option::as_mut) else {
                continue;
            };
            let animals = chunk.animals.clone();
            chunk.update_tracks(cx);
            for animal in animals {
                if animal.borrow().removed {
                    let slot = &mut self.cell_mut(at).chunks[index];
                    if let Some(chunk) = slot {
                        chunk.animals.retain(|a| !Rc::ptr_eq(a, &animal));
                    }
                } else if !done.contains(&Rc::as_ptr(&animal)) {
                    done.push(Rc::as_ptr(&animal));
                    if let Err(e) = self.update_animal(&animal, cx) {
                        // the original's exception ends the frame's updates; the others go on here
                        self.log.push(e);
                    }
                }
            }
            self.release_chunk_if_empty(at, index);
        }
    }

    /// zombie.characters.animals.VirtualAnimal.update and the `update` of each VirtualAnimalState
    fn update_animal(&mut self, animal: &VirtualRef, cx: &mut PopulationCx) -> Result<(), String> {
        use VirtualAnimalState as S;
        let (state, x, y) = {
            let a = animal.borrow();
            let known = a
                .migration_group
                .as_deref()
                .is_some_and(|g| cx.migration.contains_key(g));
            if !known {
                return Ok(());
            }
            (a.state, a.x, a.y)
        };
        let state = state.unwrap_or_else(|| {
            let zone = self.get_closest_zone(x, y, None);
            let mut a = animal.borrow_mut();
            a.state = Some(S::Follow);
            if let Some(zone) = zone {
                a.current_zone_action = self.zones.zone(zone).action.clone();
            }
            S::Follow
        });
        let hours = cx.world_age_hours;
        match state {
            S::Eat => {
                self.leave_random_track(animal, "eat", cx)?;
                let mut a = animal.borrow_mut();
                if hours - a.eat_start_time > f64::from(a.time_to_eat as f32 / 60.0) {
                    a.state = Some(S::MoveFromEat);
                    a.next_eat_time = -1.0;
                    a.debug_force_eat = false;
                }
            }
            S::Sleep => {
                self.leave_random_track(animal, "sleep", cx)?;
                let mut a = animal.borrow_mut();
                if hours > a.wake_time {
                    a.debug_force_sleep = false;
                    a.state = Some(S::MoveFromSleep);
                    a.next_rest_time = -1.0;
                }
            }
            S::Follow => self.update_follow(animal, cx)?,
            S::MoveFromEat | S::MoveFromSleep | S::MoveToEat | S::MoveToSleep => {
                self.move_along_path(animal, state, cx.thirty_fps_multiplier * 0.2, cx)?;
            }
        }
        Ok(())
    }

    /// zombie.characters.animals.VirtualAnimalState.StateFollow.update
    fn update_follow(&mut self, animal: &VirtualRef, cx: &mut PopulationCx) -> Result<(), String> {
        let distance = cx.env.multiplier / 2.0 * 0.2;
        self.move_along_path(animal, VirtualAnimalState::Follow, distance, cx)?;
        let hour = cx.env.hour;
        let hours = cx.world_age_hours;
        {
            let mut a = animal.borrow_mut();
            if a.removed {
                return Ok(());
            }
            let group = a.migration_group.clone();
            if a.next_eat_time < 0.0 {
                a.next_eat_time = get_next_eat_time(group.as_deref(), cx.migration, hours, cx.rand);
            }
            if a.current_zone_action.as_deref() == Some("Eat") && a.is_time_to_eat(hour, hours) {
                a.state = Some(VirtualAnimalState::MoveToEat);
                return Ok(());
            }
            if a.next_rest_time < 0.0 {
                a.next_rest_time =
                    get_next_sleep_time(group.as_deref(), cx.migration, hours, cx.rand);
            }
            if a.current_zone_action.as_deref() == Some("Sleep") && a.is_time_to_sleep(hour, hours)
            {
                a.state = Some(VirtualAnimalState::MoveToSleep);
                return Ok(());
            }
        }
        self.leave_random_track(animal, "walk", cx)
    }

    /// `this.addAnimalTracks(AnimalTracksDefinitions.getRandomTrack(this.animal.migrationGroup, action))`
    fn leave_random_track(
        &mut self,
        animal: &VirtualRef,
        action: &str,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let group = animal.borrow().migration_group.clone();
        let track = get_random_track(
            cx.tracks,
            group.as_deref(),
            action,
            cx.track_chance,
            cx.rand,
        )?;
        match track {
            Some(track) => self.add_animal_tracks(animal, &track, cx),
            None => Ok(()),
        }
    }

    /// zombie.characters.animals.VirtualAnimalState.addAnimalTracks: one of each kind for the group in a chunk
    fn add_animal_tracks(
        &mut self,
        animal: &VirtualRef,
        track_type: &Rc<AnimalTracksType>,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let (x, y, group) = {
            let a = animal.borrow();
            (a.x, a.y, a.migration_group.clone().unwrap_or_default())
        };
        let Some((cell, index)) = self.get_or_create_animal_chunk(x, y, cx) else {
            return Ok(());
        };
        let there = self.chunk_mut(cell, index).animal_tracks.iter().any(|t| {
            let same = |s: &Option<String>, v: &str| {
                s.as_deref().is_some_and(|s| java::equals_ignore_case(s, v))
            };
            same(&t.animal_type, &group) && same(&t.track_type, &track_type.type_)
        });
        if there {
            return Ok(());
        }
        self.add_tracks(&animal.borrow(), (cell, index), track_type, cx)
    }

    /// zombie.characters.animals.AnimalChunk.addTracks: nothing more than 20 squares from a path
    pub fn add_tracks(
        &mut self,
        animal: &VirtualAnimal,
        (cell, index): ((i32, i32), usize),
        track_type: &Rc<AnimalTracksType>,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let dist = self.get_closest_zone_dist(animal.x, animal.y);
        if dist == -1.0 || dist > 20.0 {
            return Ok(());
        }
        let now = cx.env.calendar_millis;
        let track = AnimalTracks::add_animal_track(animal, Some(track_type), now, cx.rand)?;
        self.push_track(cell, index, track);
        Ok(())
    }

    /// zombie.characters.animals.VirtualAnimalState.moveAlongPath(String, float) and moveAlongPath(float, AnimalZone)
    fn move_along_path(
        &mut self,
        animal: &VirtualRef,
        state: VirtualAnimalState,
        distance: f32,
        cx: &mut PopulationCx,
    ) -> Result<(), String> {
        let (x, y, action, speed, forward) = {
            let a = animal.borrow();
            let action = a.current_zone_action.clone();
            (a.x, a.y, action, a.speed, a.move_forward_on_zone)
        };
        let Some(mut zone_ref) = self.get_closest_zone(x, y, action.as_deref()) else {
            for a in &mut animal.borrow_mut().animals {
                a.animal_zone_id = (0, 0);
            }
            return Ok(());
        };
        // VirtualAnimalState.distanceBoost is 1
        let distance = distance * 1.0 * speed;
        let zone = self.zones.zone(zone_ref);
        let mut pos = [0.0f32; 2];
        let t = zone.get_closest_point_on_polyline(x, y, &mut pos);
        let zone_length = zone.get_polyline_length();
        let mut t2 = if forward {
            t + distance / zone_length
        } else {
            t - distance / zone_length
        };
        let junctions = zone.get_junctions_between(t, t2)?;
        if let Some(first) = junctions.first() {
            let last_point = zone.zone.points.len() as i32 / 2 - 1;
            let end_point = first.point_index_self == 0 || first.point_index_self == last_point;
            let follow = zone.action.as_deref() == Some("Follow");
            let junction = self.visit_junction(animal, state, follow, end_point, &junctions, cx);
            if let Some((junction, other_ref)) = junction {
                zone_ref = other_ref;
                let other = self.zones.zone(other_ref);
                let length = other.get_polyline_length();
                t2 = other.get_distance_of_point_from_start(junction.point_index_other)? / length;
                let first = junction.point_index_other == 0;
                let last = junction.point_index_other == other.zone.points.len() as i32 / 2 - 1;
                let mut a = animal.borrow_mut();
                a.move_forward_on_zone = first || !last && cx.rand.next_bool(2);
                t2 = if a.move_forward_on_zone {
                    t2 + 1.0 / length
                } else {
                    t2 - 1.0 / length
                };
                a.current_zone_action = other.action.clone();
            }
        }
        if t2 >= 1.0 && forward {
            t2 = 1.0;
            animal.borrow_mut().move_forward_on_zone = false;
            reached_end(animal, state, cx.world_age_hours);
        }
        if t2 <= 0.0 && !forward {
            t2 = 0.0;
            animal.borrow_mut().move_forward_on_zone = true;
            reached_end(animal, state, cx.world_age_hours);
        }
        let zone = self.zones.zone(zone_ref);
        zone.get_point_on_polyline(t2, &mut pos);
        {
            let mut a = animal.borrow_mut();
            let a = &mut *a;
            zone.get_direction_on_polyline(t2, &mut a.forward_direction);
            if !a.move_forward_on_zone {
                a.forward_direction = a.forward_direction.map(|v: f32| -v);
            }
            for iso in &mut a.animals {
                iso.animal_zone_id = zone.zone.id.unwrap_or_default();
                iso.move_forward_on_zone = a.move_forward_on_zone;
            }
        }
        self.move_animal(animal, pos[0], pos[1], cx);
        Ok(())
    }

    /// `visitJunction` of each VirtualAnimalState: the path to turn into, with its zone
    fn visit_junction(
        &self,
        animal: &VirtualRef,
        state: VirtualAnimalState,
        zone_is_follow: bool,
        end_point: bool,
        junctions: &[AnimalZoneJunction],
        cx: &mut PopulationCx,
    ) -> Option<(AnimalZoneJunction, AnimalZoneRef)> {
        use VirtualAnimalState as S;
        let mut possible = Vec::new();
        for j in junctions {
            // a junction with a zone no save knows throws in the original
            let Some(other) = j.zone_other else {
                continue;
            };
            let action = self.zones.zone(other).action.as_deref();
            if state == S::Follow {
                let a = animal.borrow();
                let (hour, hours) = (cx.env.hour, cx.world_age_hours);
                if action == Some("Eat") && a.is_time_to_eat(hour, hours)
                    || action == Some("Sleep") && a.is_time_to_sleep(hour, hours)
                {
                    return Some((*j, other));
                }
            }
            if action == Some("Follow") {
                possible.push((*j, other));
            }
        }
        match state {
            S::Follow => {
                let stay =
                    zone_is_follow && !end_point && cx.rand.next_bool(possible.len() as i32 + 1);
                if stay {
                    None
                } else {
                    pick_random(&possible, cx.rand)
                }
            }
            S::MoveFromEat | S::MoveFromSleep => {
                let junction = pick_random(&possible, cx.rand)?;
                animal.borrow_mut().state = Some(S::Follow);
                Some(junction)
            }
            _ => None,
        }
    }

    /// zombie.characters.animals.AnimalManagerWorker.saveRealAnimals: each real animal's state, forward direction and
    /// `getLastCellSavedTo`; gives back the cell each was saved to (its new `lastCellSavedTo`)
    #[allow(clippy::type_complexity)]
    pub fn save_real_animals(
        &mut self,
        animals: Vec<(IsoAnimal, [f32; 2], Option<(i32, i32)>)>,
        cx: &mut PopulationCx,
    ) -> Vec<Option<(i32, i32)>> {
        let mut saved_to = Vec::with_capacity(animals.len());
        for (animal, forward, last) in animals {
            // checkLastCellSavedTo
            let here = (
                pz_math::fastfloor(animal.x / 256.0),
                pz_math::fastfloor(animal.y / 256.0),
            );
            if last.is_some_and(|l| l != here) {
                self.remove_from_world(last, cx);
            }
            let (x, y) = (pz_math::fastfloor(animal.x), pz_math::fastfloor(animal.y));
            let Some(cell) = self.cell_of_square(x, y) else {
                saved_to.push(last);
                continue;
            };
            self.load_if_needed(cell, cx);
            let v = VirtualAnimal::of_real(animal, forward, cx.rand);
            let c = self.cell_mut(cell);
            c.save_real_animal_hack.push(v);
            c.data_changed = true;
            saved_to.push(Some(cell));
        }
        saved_to
    }

    /// zombie.iso.IsoMetaGrid.saveCells("metagrid", "metacell_%d_%d.bin", IsoMetaCell::save)
    pub fn save_metacells(&mut self) {
        let Some(dir) = self.save_dir.as_ref().map(|d| d.join("metagrid")) else {
            return;
        };
        let mut left = std::mem::take(&mut self.metacells_to_save);
        if left.is_empty() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.log.push(format!("metagrid: {e}"));
        }
        left.retain(|(x, y)| {
            let done = std::fs::write(dir.join(format!("metacell_{x}_{y}.bin")), [1]);
            let done = done.map_err(|e| self.log.push(format!("metacell_{x}_{y}.bin: {e}")));
            done.is_err()
        });
        self.metacells_to_save = left;
    }

    /// zombie.characters.animals.AnimalManagerWorker.save: the cells that changed
    pub fn save(&mut self, now_millis: i64) {
        for at in self.loaded_cells.clone() {
            if std::mem::take(&mut self.cell_mut(at).data_changed) {
                self.save_cell(at, now_millis);
            }
        }
    }

    /// zombie.characters.animals.AnimalCell.save
    fn save_cell(&mut self, at: (i32, i32), now_millis: i64) {
        let Some(file) = self.cell_file(at) else {
            return;
        };
        let cell = self.cell_mut(at);
        if !cell.loaded {
            return;
        }
        let bytes = save_cell_data(cell, now_millis);
        let folder = file.parent().map_or(Ok(()), std::fs::create_dir_all);
        if let Err(e) = folder.and_then(|()| std::fs::write(&file, bytes)) {
            self.log.push(format!("{}: {e}", file.display()));
        }
    }

    /// zombie.characters.animals.AnimalPopulationManager.stop: the changed cells are written, all are dropped
    pub fn stop(&mut self, now_millis: i64) {
        self.stopped = true;
        self.save(now_millis);
        self.loaded_cells.clear();
        self.cells.clear();
        self.chunks_with_tracks.clear();
    }

    /// The tracks of zombie.characters.animals.AnimalTracks.getNearestTracks: those of the square's cell within the
    /// radius; `None` outside the grid (the caller checks that the square is loaded)
    pub fn get_nearest_tracks(
        &mut self,
        (x, y): (i32, i32),
        radius: i32,
        cx: &mut PopulationCx,
    ) -> Option<Vec<Rc<AnimalTracks>>> {
        let at = self.cell_of_square(x, y)?;
        self.load_if_needed(at, cx);
        let tracks = self
            .cell_mut(at)
            .chunks
            .iter()
            .flatten()
            .flat_map(|c| &c.animal_tracks);
        let near = tracks.filter(|t| t.dist_to_proper((x, y)) <= radius as f32);
        Some(near.cloned().collect())
    }

    /// Every virtual animal of the loaded cells, for the map's debug drawing and the tests
    pub fn virtual_animals(&self) -> Vec<VirtualRef> {
        let cells = self.loaded_cells.iter().filter_map(|c| self.cells.get(c));
        let chunks = cells.flat_map(|c| c.chunks.iter().flatten());
        chunks.flat_map(|c| c.animals.iter().cloned()).collect()
    }
}

/// The world coordinates of a cell's chunk
fn chunk_at((x, y): (i32, i32), index: usize) -> (i32, i32) {
    (x * 32 + index as i32 % 32, y * 32 + index as i32 / 32)
}

/// zombie.util.list.PZArrayUtil.pickRandom(List)
fn pick_random<T: Copy>(list: &[T], rand: &mut Rand) -> Option<T> {
    if list.is_empty() {
        return None;
    }
    list.get(rand.next(list.len() as i32) as usize).copied()
}

/// `reachedEnd` of StateMoveToEat and StateMoveToSleep, with the constructors of the states they start
fn reached_end(animal: &VirtualRef, state: VirtualAnimalState, world_age_hours: f64) {
    let mut a = animal.borrow_mut();
    match state {
        VirtualAnimalState::MoveToEat => {
            a.eat_start_time = world_age_hours;
            a.state = Some(VirtualAnimalState::Eat);
        }
        VirtualAnimalState::MoveToSleep => {
            a.wake_time = world_age_hours + f64::from(a.time_to_sleep as f32 / 60.0);
            a.state = Some(VirtualAnimalState::Sleep);
        }
        _ => {}
    }
}

/// zombie.characters.animals.AnimalCell.save(ByteBuffer): the real animals go with the chunk they stand on
fn save_cell_data(cell: &mut AnimalCell, now_millis: i64) -> Vec<u8> {
    let mut output = ByteBufferWriter::new();
    output.put_int(WORLD_VERSION);
    let real = std::mem::take(&mut cell.save_real_animal_hack);
    let place =
        |v: &VirtualAnimal| cell.index_of_square(pz_math::fastfloor(v.x), pz_math::fastfloor(v.y));
    let places: Vec<Option<usize>> = real.iter().map(place).collect();
    for &index in places.iter().flatten() {
        cell.chunks[index].get_or_insert_with(AnimalChunk::default);
    }
    for (i, chunk) in cell.chunks.iter().enumerate() {
        match chunk {
            None => {
                // AnimalChunk.saveEmpty
                output.put_short(0);
                output.put_short(0);
            }
            Some(chunk) => {
                let here = real.iter().zip(&places).filter(|(_, p)| **p == Some(i));
                let here: Vec<&VirtualAnimal> = here.map(|(v, _)| v).collect();
                chunk.save(&mut output, &here, now_millis);
            }
        }
    }
    output.bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java::JavaHashMap;
    use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
    use crate::zombie::characters::animals::animal_genome_definitions::Genome;
    use crate::zombie::characters::animals::migration_group_definitions::MigrationGroupDefinitions;

    /// Statics for a population of groups without animals
    struct World {
        rand: Rand,
        defs: JavaHashMap<Rc<super::super::animal_definitions::AnimalDefinitions>>,
        genome: Genome,
        migration: MigrationDefs,
        tracks: TracksDefs,
        hours: f64,
    }

    impl World {
        fn new() -> Self {
            let mut migration = MigrationDefs::default();
            let deer = MigrationGroupDefinitions {
                type_: "deer".into(),
                ..MigrationGroupDefinitions::default()
            };
            migration.put("deer".into(), deer);
            World {
                rand: Rand::new(CellularAutomatonRng::new([1, 2, 3, 4])),
                defs: JavaHashMap::default(),
                genome: Genome::default(),
                migration,
                tracks: TracksDefs::default(),
                hours: 0.0,
            }
        }
        fn cx(&mut self) -> PopulationCx<'_> {
            PopulationCx {
                rand: &mut self.rand,
                defs: AnimalDefs {
                    defs: &self.defs,
                    genome: &self.genome,
                },
                migration: &self.migration,
                tracks: &self.tracks,
                env: AnimalEnv {
                    multiplier: 1.0,
                    ..AnimalEnv::default()
                },
                world_age_hours: self.hours,
                thirty_fps_multiplier: 1.0,
                track_chance: 1,
                paths: None,
            }
        }
    }

    /// One cell with a path of 40 squares and an "Eat" path of 20 that leaves its end
    fn zones() -> AnimalZoneGrid {
        let mut grid = AnimalZoneGrid::default();
        let path = |x, w, points, action, spawn| {
            AnimalZone::new_polyline([x, 10, 0], [w, 1], points, 0, action, Some("deer"), spawn)
        };
        grid.register(path(10, 41, vec![10, 10, 50, 10], "Follow", true));
        grid.register(path(50, 21, vec![50, 10, 70, 10], "Eat", false));
        grid
    }

    /// The first load of a cell spawns its group once, on the path; walking keeps it on the paths; a loaded chunk
    /// takes the animals out of the population.
    #[test]
    fn a_group_walks_its_path_until_a_chunk_loads() {
        let mut world = World::new();
        let mut p = AnimalPopulation::new(zones(), None);
        assert_eq!(p.zones.zones[0].junctions.as_ref().map(Vec::len), Some(1));
        p.load_chunk(31, 31, &mut world.cx());
        let animals = p.virtual_animals();
        assert_eq!(animals.len(), 1);
        for frame in 0..2000 {
            world.hours = f64::from(frame) / 100.0;
            p.update_virtual_animals(&mut world.cx());
            let a = animals[0].borrow();
            assert!(
                a.y == 10.5 && (10.5..=70.5).contains(&a.x),
                "{} {}",
                a.x,
                a.y
            );
        }
        assert_eq!(p.log, Vec::<String>::new());
        assert_eq!(p.virtual_animals().len(), 1);
        for x in 1..9 {
            p.load_chunk(x, 1, &mut world.cx());
        }
        assert_eq!((p.virtual_animals().len(), p.to_main.len()), (0, 1));
    }

    /// Two groups with the same id on one chunk are one; the empty chunk is dropped when it leaves.
    #[test]
    fn a_group_joins_the_one_with_its_id() {
        let mut world = World::new();
        let mut p = AnimalPopulation::new(AnimalZoneGrid::default(), None);
        for _ in 0..2 {
            let mut v = VirtualAnimal::new(&mut world.rand);
            (v.x, v.y, v.id) = (4.0, 4.0, 7.0);
            p.add_animal(Rc::new(RefCell::new(v)), &mut world.cx());
        }
        let all = p.virtual_animals();
        assert_eq!(all.len(), 1);
        p.move_animal(&all[0], 100.0, 4.0, &mut world.cx());
        assert_eq!(p.chunks_with_tracks.iter().collect::<Vec<_>>(), [&(12, 0)]);
        assert!(p.cells[&(0, 0)].chunks[0].is_none());
    }

    /// What a cell writes, it reads: a real animal's place, the tracks, the groups' times.
    #[test]
    fn a_cell_round_trips() -> Result<(), String> {
        let mut world = World::new();
        let mut p = AnimalPopulation::new(AnimalZoneGrid::default(), None);
        let mut v = VirtualAnimal::new(&mut world.rand);
        (v.x, v.y, v.next_eat_time) = (100.0, 250.0, 12.5);
        v.migration_group = Some("deer".into());
        p.add_animal(Rc::new(RefCell::new(v)), &mut world.cx());
        p.push_track((0, 0), 5, AnimalTracks::default());
        let bytes = save_cell_data(p.cell_mut((0, 0)), 0);
        let mut q = AnimalPopulation::new(AnimalZoneGrid::default(), None);
        let cell = q.cell_mut((0, 0));
        cell.loaded = true;
        cell.chunks = (0..1024).map(|_| None).collect();
        q.load_cell_data((0, 0), &bytes, &mut world.cx())?;
        assert_eq!(save_cell_data(q.cell_mut((0, 0)), 0), bytes);
        q.loaded_cells.push((0, 0));
        assert_eq!(q.virtual_animals()[0].borrow().next_eat_time, 12.5);
        Ok(())
    }
}
