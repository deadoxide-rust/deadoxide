//! zombie.iso.worldgen.zones.ZoneGenerator over the session's map: the animal paths of a cell that has no animal zones.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::super::exposed_player::with_tables;
use super::super::exposer::{Fail, JavaStatics};
use super::thrown;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::zombie::characters::animals::animal_population::AnimalPaths;
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_lot::IsoLot;
use crate::zombie::iso::iso_meta_chunk::IsoMetaChunk;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::lot_header::LotHeader;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
use crate::zombie::iso::worldgen::world_gen_params::WorldGenParams;
use crate::zombie::iso::worldgen::world_gen_reader::WorldGenReader;
use crate::zombie::iso::worldgen::zones::animals_path_config::AnimalsPathConfig;
use crate::zombie::iso::worldgen::zones::zone_generator::{gen_animals_path, PathGround};

/// What the generator keeps between two cells
pub struct ZoneGenerator {
    configs: Vec<AnimalsPathConfig>,
    /// `BiomeMap.getForagingZones()`
    foraging: Vec<Option<String>>,
    params: WorldGenParams,
}

impl ZoneGenerator {
    /// ZoneGenerator.<init>, with the seed of the save
    pub fn new(s: &Rc<JavaStatics>, save_dir: &Path) -> Result<Self, Fail> {
        let sandbox = s.state.sandbox_options.borrow().clone();
        let sandbox = sandbox.ok_or_else(|| thrown("SandboxOptions".into()))?;
        let sandbox = sandbox.0.borrow();
        let reader = WorldGenReader { sandbox: &sandbox };
        let table = |name: &str| {
            let t = KahluaTableImpl::rawget_table(&s.env()?, name).map_err(Fail::Lua)?;
            t.ok_or_else(|| thrown(format!("no table {name}")))
        };
        let configs = reader
            .load_animals_path(&table("animals_path_config")?)
            .map_err(Fail::Lua)?;
        let biomes = reader
            .load_biome_map_config(&table("biome_map_config")?)
            .map_err(Fail::Lua)?;
        let file = save_dir.join("map_worldgen.bin");
        let data = std::fs::read(&file).map_err(|e| thrown(format!("map_worldgen.bin: {e}")))?;
        let (params, error) = WorldGenParams::load(&data);
        if let Some(e) = error {
            return Err(thrown(format!("map_worldgen.bin: {e}")));
        }
        Ok(ZoneGenerator {
            configs,
            foraging: biomes.values().map(|e| e.zone.clone()).collect(),
            params,
        })
    }
}

/// The generator with the world it reads
pub struct SessionPaths<'a> {
    pub s: &'a Rc<JavaStatics>,
    pub generator: &'a ZoneGenerator,
    /// the option AnimalPathChance
    pub chance: i32,
}

impl AnimalPaths for SessionPaths<'_> {
    fn gen_animals_path(&self, cell_x: i32, cell_y: i32) -> Result<Vec<AnimalZone>, String> {
        let zones = self.s.state.map_zones.borrow();
        let ground = Ground {
            s: self.s,
            foraging: &self.generator.foraging,
            grid: zones.grid.as_ref().ok_or("no meta grid")?,
            trees: RefCell::default(),
            packs: RefCell::default(),
            error: RefCell::default(),
        };
        let (configs, params) = (&self.generator.configs, &self.generator.params);
        let made = gen_animals_path((cell_x, cell_y), configs, params, self.chance, &ground)?;
        match ground.error.into_inner() {
            Some(e) => Err(e),
            None => Ok(made),
        }
    }
}

struct Ground<'a> {
    s: &'a Rc<JavaStatics>,
    foraging: &'a [Option<String>],
    grid: &'a IsoMetaGrid,
    /// `treeCounts`
    trees: RefCell<HashMap<(i32, i32), i32>>,
    packs: RefCell<HashMap<PathBuf, Vec<u8>>>,
    /// the first lot that could not be read
    error: RefCell<Option<String>>,
}

impl Ground<'_> {
    fn chunk_has(&self, (x, y): (i32, i32), test: impl Fn(Option<&str>) -> bool) -> bool {
        let chunk: Option<&IsoMetaChunk> = self.grid.get_chunk_data(x, y);
        let zones = chunk.map_or(&[][..], IsoMetaChunk::zones);
        zones
            .iter()
            .any(|r| test(self.grid.zones[r.0 as usize].type_.as_deref()))
    }

    /// ZoneGenerator.PlaceLot of level 0: the squares of the lot not done yet, and those with a tree
    fn place_lot(
        &self,
        (lot, info): (&IsoLot, &LotHeader),
        trees: &mut [bool; 64],
        done: &mut [bool; 64],
    ) -> Result<i32, String> {
        let min_level = lot.min_level.max(-32);
        let max_level = (lot.max_level - 1).min(31);
        if !(min_level..=max_level).contains(&0) {
            return Ok(0);
        }
        with_tables(self.s, |_, t| {
            let mut non_empty = 0;
            for x in 0..8usize {
                for y in 0..8usize {
                    let at = x + y * 8;
                    if done[at] {
                        non_empty += 1;
                        continue;
                    }
                    let offset = lot.offset_in_data[at + (-info.min_level * 64) as usize];
                    let Ok(offset) = usize::try_from(offset) else {
                        continue;
                    };
                    let count = lot.data[offset] as usize;
                    if count == 0 {
                        continue;
                    }
                    done[at] = true;
                    non_empty += 1;
                    for tile in &lot.data[offset + 1..=offset + count] {
                        let name = &info.tiles_used[*tile as usize];
                        let sprite = t.sprites.named_map.get(&**name);
                        trees[at] |= sprite.is_some_and(|r| {
                            t.sprites.sprite(*r).get_tile_type() == IsoObjectType::tree
                        });
                    }
                }
            }
            Ok(non_empty)
        })
        .map_err(|e| format!("{e:?}"))
    }

    fn count_trees(&self, chunk_x: i32, chunk_y: i32) -> Result<i32, String> {
        let cell_x = pz_math::fastfloor(chunk_x as f32 / 32.0);
        let cell_y = pz_math::fastfloor(chunk_y as f32 / 32.0);
        let header = format!("{cell_x}_{cell_y}.lotheader");
        let pack_name = format!("world_{cell_x}_{cell_y}.lotpack");
        let (mut trees, mut done) = ([false; 64], [false; 64]);
        // the header's own folder first, then those of a lower priority that have the cell
        for map in &self.grid.map_files {
            let (Some(info), Some(path)) = (
                map.info_headers.get(&header),
                map.info_file_names.get(&pack_name),
            ) else {
                continue;
            };
            let mut packs = self.packs.borrow_mut();
            if !packs.contains_key(path) {
                let data = crate::vfs::read(path).map_err(|e| format!("{pack_name}: {e}"))?;
                packs.insert(path.clone(), data);
            }
            let mut lot = IsoLot::default();
            if let Some(e) = lot.load(info, &packs[path], cell_x, cell_y, chunk_x, chunk_y) {
                return Err(format!("{pack_name}: {e}"));
            }
            if self.place_lot((&lot, info), &mut trees, &mut done)? == 64 {
                break;
            }
        }
        Ok(trees.iter().filter(|t| **t).count() as i32)
    }
}

impl PathGround for Ground<'_> {
    fn does_have_zone(&self, chunk_x: i32, chunk_y: i32, zone: &str) -> bool {
        self.chunk_has((chunk_x, chunk_y), |t| {
            t.is_some_and(|t| t.eq_ignore_ascii_case(zone))
        })
    }
    fn does_have_foraging(&self, chunk_x: i32, chunk_y: i32) -> bool {
        self.chunk_has((chunk_x, chunk_y), |t| {
            self.foraging.iter().any(|f| f.as_deref() == t)
        })
    }
    fn get_trees(&self, chunk_x: i32, chunk_y: i32) -> i32 {
        let at = (chunk_x, chunk_y);
        if let Some(n) = self.trees.borrow().get(&at) {
            return *n;
        }
        let n = self.count_trees(chunk_x, chunk_y).unwrap_or_else(|e| {
            self.error.borrow_mut().get_or_insert(e);
            0
        });
        self.trees.borrow_mut().insert(at, n);
        n
    }
}

impl super::super::client_boot::MenuSession {
    /// For a check against a save of the original: the paths the generator gives a cell, and those the save holds
    /// there. Each is its action, its animal and its points.
    pub fn animal_paths_of(&self, cell: (i32, i32)) -> Result<[Vec<String>; 2], String> {
        let s = &self.lm.statics;
        let tracks = s.state.live_animals.tracks.borrow();
        let generator = tracks.generator.as_ref().ok_or("no generator")?;
        let population = tracks.population.as_ref().ok_or("no animals")?;
        let sandbox = s.state.sandbox_options.borrow().clone();
        let sandbox = sandbox.ok_or("no sandbox")?;
        let chance = sandbox.0.borrow().get_int("AnimalPathChance");
        let chance = chance.ok_or("no AnimalPathChance")?;
        let paths = SessionPaths {
            s,
            generator,
            chance,
        };
        let line =
            |z: &AnimalZone| format!("{:?} {:?} {:?}", z.action, z.animal_type, z.zone.points);
        let saved = population.zones.in_cell(cell.0, cell.1).iter();
        Ok([
            paths
                .gen_animals_path(cell.0, cell.1)?
                .iter()
                .map(line)
                .collect(),
            saved.map(|r| line(population.zones.zone(*r))).collect(),
        ])
    }
}
