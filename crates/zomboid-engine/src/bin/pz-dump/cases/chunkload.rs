//! `pz-dump chunkload <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>`: the chunk data a
//! single-player Continue loads, in the port's World Streamer order (CellLoader.LoadCellBinaryChunk's jobs through
//! WorldStreamer.threadLoop, as `cellload` proves it), each chunk loaded and passed through
//! IsoChunk.loadInWorldStreamerThread, printed as tests/original_probe/ChunkLoadProbe.java prints the original's: the
//! `chunksave` dump of the chunk, then one M line per square (properties, hasTypes, collide/path/vision matrices).
//! The world is the oracle server's (as `chunksave` builds it) and Rand is java.util.Random(12345) before the first load.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use zomboid_engine::java;
use zomboid_engine::zombie::basements::{BasementPlacement, Basements};
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::inventory::inventory_item::ItemFactory;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::iso::cell_loader::load_cell_binary_chunk_cell;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_load::{self, ChunkLoadContext};
use zomboid_engine::zombie::iso::iso_chunk_map::ChunkStatics;
use zomboid_engine::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use zomboid_engine::zombie::iso::iso_world::{
    self, TileDefinitions, VANILLA_TILE_DEFINITION_FILES,
};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::iso::world_streamer::{ChunkLoadHost, WorldStreamer};
use zomboid_engine::zombie::radio::channel_category::{ChannelCategory, GameMode};
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::radio::radio_data::RadioText;
use zomboid_engine::zombie::radio::scripting::radio_channel::RadioChannel;
use zomboid_engine::zombie::radio::zomboid_radio::{ChannelNames, InitInputs, ZomboidRadio};
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::scripting::sprite_config::init_scripts_post_tile_def;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

use crate::common::save_dump;

/// What the per-chunk load reads: the oracle server's world.
struct World<'a> {
    save: &'a Path,
    sprites: &'a mut IsoSpriteManager,
    alias: &'a TilePropertyAliasMap,
    defs: &'a TileDefinitions,
    dictionary: &'a DictionaryData,
    items: &'a dyn ItemFactory,
    meta_grid: &'a mut IsoMetaGrid,
    rand: &'a mut RandAbstract<java::Random>,
    /// Basements.basementPlacements of the oracle server's world (seed DeadOxideOracle)
    media: &'a Path,
    basement_placements: &'a [BasementPlacement],
    lotpack_cache: Option<(PathBuf, Vec<u8>)>,
    logged: Vec<String>,
}

/// The World Streamer's calls: the data load through the ported `iso_chunk_load::load_chunk` (IsoChunkMap's statics as
/// the chunk pool), loadInWorldStreamerThread on the loaded chunk, the dump once the next job starts (or the streamer is
/// done).
struct Host<'a> {
    world: World<'a>,
    pending: Option<IsoChunk>,
    out: String,
    /// the chunks loadInWorldStreamerThread ran on, in the streamer's order (what `cutaway` builds its chunk window from)
    placed: Vec<IsoChunk>,
}

impl Host<'_> {
    fn flush(&mut self) {
        let Some(mut ch) = self.pending.take() else {
            return;
        };
        if ch.save.is_none() {
            ch.save = Some(Box::default());
        }
        save_dump::chunk(
            &mut self.out,
            self.world.sprites,
            self.world.dictionary,
            &ch,
        );
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                    continue;
                };
                let flags: Vec<&str> = sq
                    .properties
                    .get_flags_list()
                    .iter()
                    .map(|f| f.name())
                    .collect();
                let _ = write!(
                    self.out,
                    "M\t{}\t{}\t{}\t{}\t",
                    sq.x,
                    sq.y,
                    sq.z,
                    flags.join(",")
                );
                for k in sq.properties.get_property_names(self.world.alias) {
                    let _ = write!(
                        self.out,
                        "{k}={};",
                        sq.properties.get(self.world.alias, k).unwrap_or("null")
                    );
                }
                let _ = writeln!(
                    self.out,
                    "\t{:x}\t{:x}\t{:x}\t{:x}",
                    sq.has_types, sq.collide_matrix, sq.path_matrix, sq.vision_matrix
                );
            }
        }
    }
}

impl ChunkLoadHost for Host<'_> {
    fn load_chunk(&mut self, _c: &mut IsoChunk, wx: i32, wy: i32) -> bool {
        // the World Streamer calls load_chunk_in
        self.flush();
        let _ = writeln!(
            self.out,
            "K	{wx}	{wy}	FAIL	load_chunk without IsoChunkMap statics"
        );
        false
    }
    /// zombie.iso.IsoChunk.LoadChunk(wx, wy, null) on the job's chunk (`iso_chunk_load::load_chunk`)
    fn load_chunk_in(&mut self, st: &mut ChunkStatics, chunk: &mut IsoChunk) -> bool {
        self.flush();
        let (wx, wy) = (chunk.wx, chunk.wy);
        let w = &mut self.world;
        let mut ctx = ChunkLoadContext {
            sprites: &mut *w.sprites,
            alias: w.alias,
            glass_removed_window_sprite_map: &w.defs.glass_removed_window_sprite_map,
            smashed_window_sprite_map: &w.defs.smashed_window_sprite_map,
            dictionary: w.dictionary,
            items: w.items,
            meta_grid: &mut *w.meta_grid,
            rand: &mut *w.rand,
            save_dir: w.save,
            chunk_store: st,
            logged: &mut w.logged,
            // LockedHouses is 6 in the dedicated server's default sandbox preset, which the probe runs under.
            locked_houses: 6,
            add_zombie_on_cell_load: true,
            do_worldgen: true,
            do_foraging: true,
            media: w.media,
            basement_placements: w.basement_placements,
            lotpack_cache: &mut w.lotpack_cache,
            missing_tiles: Vec::new(),
            not_ported: Vec::new(),
            gaps: Vec::new(),
        };
        let loaded = iso_chunk_load::load_chunk(&mut ctx, chunk, wx, wy);
        for m in &ctx.not_ported {
            eprintln!("chunk {wx},{wy}: not ported: {m}");
        }
        for g in &ctx.gaps {
            eprintln!("chunk {wx},{wy}: gap: {g}");
        }
        if loaded {
            self.pending = Some(chunk.clone());
        } else {
            let _ = writeln!(self.out, "K	{wx}	{wy}	NOTLOADED");
        }
        loaded
    }
    fn vehicles_load_chunk(&mut self, _c: &mut IsoChunk) {}
    fn load_in_world_streamer_thread(&mut self, c: &mut IsoChunk) {
        let rand = &mut *self.world.rand;
        c.load_in_world_streamer_thread(
            self.world.sprites,
            self.world.meta_grid,
            self.world.alias,
            &mut |n| rand.next(n),
        );
        self.pending = Some(c.clone());
        self.placed.push(c.clone());
    }
    fn do_load_gridsquare(&mut self, _c: &mut IsoChunk) {}
    fn set_cache(&mut self, _c: &mut IsoChunk) {}
    fn debug_log(&mut self, line: &str) {
        eprintln!("{line}");
    }
    fn on_post_map_load(&mut self, _wx: i32, _wy: i32) {}
}

/// The sprites as IsoWorld.init leaves them (`IsoWorld::init_with_worldgen_bounds`): the vanilla tile definitions with the
/// entity names as `EntityScriptName` values, ScriptManager.PostTileDefinitions (SpriteConfig of the entity scripts),
/// IsoWorld.loadedTileDefinitions (the server has no textures).
fn tile_definitions(
    root: &Path,
    scripts: &ScriptManager,
) -> Result<(IsoSpriteManager, TilePropertyAliasMap, TileDefinitions), String> {
    let mut files = Vec::new();
    for (f, n) in VANILLA_TILE_DEFINITION_FILES {
        let p = root.join("media").join(f);
        files.push((
            f,
            n,
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?,
        ));
    }
    let mut defs = TileDefinitions::default();
    let mut alias = TilePropertyAliasMap::default();
    let mut sm = IsoSpriteManager::new();
    for (f, n, data) in &files {
        if let Err(e) = defs.load_tile_definitions_property_strings(data, f, *n) {
            eprintln!("PROBE strings {f}: {e}");
        }
    }
    defs.set_custom_property_values()?;
    let entity_names: Vec<String> = scripts.entities.iter().map(|e| e.name.clone()).collect();
    defs.generate_tile_property_lookup_tables(&mut alias, &entity_names);
    for (f, n, data) in &files {
        if let Err(e) = iso_world::load_tile_definitions(&mut sm, &alias, data, f, *n) {
            eprintln!("PROBE load {f}: {e}");
        }
    }
    iso_world::register_fake_jumbo_tree(&mut sm, &alias, 7);
    sm.add_sprite("media/ui/missing-tile.png");
    let entities: Vec<_> = scripts
        .entities
        .iter()
        .map(|e| (e.name.clone(), e.sprite_config.clone()))
        .collect();
    for name in init_scripts_post_tile_def(&mut sm, &alias, &entities) {
        eprintln!("SpriteConfig of entity {name} not applied");
    }
    defs.loaded_tile_definitions(&mut sm, &alias, &|_| false)?;
    Ok((sm, alias, defs))
}

/// The oracle world after the chunk window is loaded: the chunk dump, the chunks the streamer placed, the sprites, the
/// property aliases and the meta grid.
pub struct Built {
    pub out: String,
    pub placed: Vec<IsoChunk>,
    pub sprites: IsoSpriteManager,
    pub alias: TilePropertyAliasMap,
    pub meta: IsoMetaGrid,
}

pub fn chunkload(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    Ok(build(root, save, args)?.out)
}

pub fn build(root: &Path, save: &Path, args: &[String]) -> Result<Built, String> {
    let n: Vec<i32> = args
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let [xa, ya, width, min_x, min_y, max_x, max_y] = n[..] else {
        return Err(
            "chunkload: <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>".into(),
        );
    };
    // the oracle server's world, as `chunksave` builds it
    let media = root.join("media");
    let scripts = ScriptManager::load(root)?;
    let (mut sm, alias, defs) = tile_definitions(root, &scripts)?;
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    g.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);
    let seed = java::string_hash_code("DeadOxideOracle") as i64;
    let basements = Basements::before_load_meta_grid(&media, &mut g, &dirs, seed)?;
    let dict_path = save.join("WorldDictionary.bin");
    let mut dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(&dict_path).map_err(|e| format!("{}: {e}", dict_path.display()))?,
    )?;
    zomboid_engine::zombie::world::world_dictionary::register_vanilla_items(
        &mut dictionary,
        &scripts,
    )?;
    let media_path = save.join("recorded_media.bin");
    let recorded_media = RecordedMedia::load(
        &std::fs::read(&media_path).map_err(|e| format!("{}: {e}", media_path.display()))?,
    )?;
    let lua_path = media.join("lua/shared/RecordedMedia/recorded_media.lua");
    let mut factory = InventoryItemFactory::new(
        &dictionary,
        &scripts,
        recorded_media,
        &std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?,
    );
    // what the item creation draws read: the flatpack sprites and the oracle server's radio channels
    factory.set_flatpack_sprites(&sm, &alias);
    factory.set_radio_channels(&oracle_radio_channels(root)?);
    let mut rand = RandAbstract::new(java::Random::new(12345));

    // the port's job order: CellLoader.LoadCellBinaryChunk's chunk map jobs, then WorldStreamer.threadLoop
    let (wx, wy) = (fastfloor(xa as f32 / 8.0), fastfloor(ya as f32 / 8.0));
    let mut st = ChunkStatics {
        chunk_grid_width: width,
        chunk_width_in_tiles: width * 8,
        world_xa: xa,
        world_ya: ya,
        ..ChunkStatics::default()
    };
    let mut h = Host {
        world: World {
            save,
            sprites: &mut sm,
            alias: &alias,
            defs: &defs,
            dictionary: &dictionary,
            items: &factory,
            meta_grid: &mut g,
            rand: &mut rand,
            media: &media,
            basement_placements: &basements.basement_placements,
            lotpack_cache: None,
            logged: Vec::new(),
        },
        pending: None,
        out: String::new(),
        placed: Vec::new(),
    };
    // zombie.iso.IsoMetaGrid.isValidChunk over the given bounds
    let valid = |x: i32, y: i32| {
        let (x, y) = (x * 8, y * 8);
        x >= min_x * 256 && x < (max_x + 1) * 256 && y >= min_y * 256 && y < (max_y + 1) * 256
    };
    load_cell_binary_chunk_cell(&mut st, &mut h, valid, false, false, wx, wy)?;
    let players = [None; 4];
    while st.streamer.is_busy() {
        WorldStreamer::thread_loop(&mut st, &players, &mut h)?;
    }
    h.flush();
    for l in &h.world.logged {
        eprintln!("logged: {l}");
    }
    let (out, placed) = (std::mem::take(&mut h.out), std::mem::take(&mut h.placed));
    drop(h);
    Ok(Built {
        out,
        placed,
        sprites: sm,
        alias,
        meta: g,
    })
}

/// A `java.util.Random` that counts its `next(bits)` calls (the probe's CountingRandom).
struct CountingRandom {
    r: java::Random,
    n: u32,
}

impl CountingRandom {
    fn next(&mut self, bits: u32) -> i32 {
        self.n += 1;
        self.r.next(bits)
    }
}

impl java::JavaRandom for CountingRandom {
    /// java.util.Random.nextInt(int bound)
    fn next_int_bound(&mut self, bound: i32) -> i32 {
        let mut r = self.next(31);
        let m = bound.wrapping_sub(1);
        if bound & m == 0 {
            ((bound as i64).wrapping_mul(r as i64) >> 31) as i32
        } else {
            let mut u = r;
            loop {
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                u = self.next(31);
            }
            r
        }
    }
    /// java.util.Random.nextFloat()
    fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }
}

struct KeyText;

impl RadioText for KeyText {
    fn text(&mut self, key: &str) -> Result<String, String> {
        Ok(key.to_string())
    }
}

const EBS_NAME: &str = "Automated Emergency Broadcast System";

/// The oracle server's radio channel tables: ZomboidRadio.Init of a new game (RadioData.xml), with the Lua
/// `DynamicRadio.OnLoadRadioScripts` channel at a random frequency in 88000..108000 (each server start draws its own;
/// every radio script's range holds that whole band, so the creation draws do not depend on which).
pub fn oracle_radio_channels(root: &Path) -> Result<ChannelNames, String> {
    let mut zr = ZomboidRadio::new(GameMode::Server, 0);
    let inp = InitInputs {
        saved_world_version: -1,
        time_since_apo: 1,
        nights_survived: 0,
        hour: 0,
        game_mode: "Multiplayer",
        radio_save: None,
    };
    let mut rand = RandAbstract::new(java::Random::new(0));
    let mut handler =
        |radio: &mut ZomboidRadio, _new: bool, rand: &mut RandAbstract<java::Random>| {
            let f = radio.names.get_random_frequency(88000, 108000, rand);
            let mut ch =
                RadioChannel::new_dynamic(EBS_NAME, f, ChannelCategory::Emergency, "EMRG-711984");
            ch.set_air_counter_multiplier(1.0);
            radio.add_channel(ch, false);
        };
    zr.init(root, &inp, &mut KeyText, &mut rand, &mut handler)?;
    Ok(zr.names)
}

/// `pz-dump itemcreate <root> <save>`: what tests/original_probe/ItemCreateProbe.java prints, from the port: the radio
/// channel lists, then per registry id of the save's WorldDictionary.bin the next() calls of the creation draws
/// (`InventoryItemFactory::create_draws`, a counting java.util.Random(id) per id) and what they set.
pub fn itemcreate(root: &Path, save: &Path) -> Result<String, String> {
    let scripts = ScriptManager::load(root)?;
    let (sm, alias, _defs) = tile_definitions(root, &scripts)?;
    let dict_path = save.join("WorldDictionary.bin");
    let mut dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(&dict_path).map_err(|e| format!("{}: {e}", dict_path.display()))?,
    )?;
    zomboid_engine::zombie::world::world_dictionary::register_vanilla_items(
        &mut dictionary,
        &scripts,
    )?;
    let media_path = save.join("recorded_media.bin");
    let recorded_media = RecordedMedia::load(
        &std::fs::read(&media_path).map_err(|e| format!("{}: {e}", media_path.display()))?,
    )?;
    let lua_path = root.join("media/lua/shared/RecordedMedia/recorded_media.lua");
    let mut factory = InventoryItemFactory::new(
        &dictionary,
        &scripts,
        recorded_media,
        &std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?,
    );
    factory.set_flatpack_sprites(&sm, &alias);
    let names = oracle_radio_channels(root)?;
    factory.set_radio_channels(&names);
    let mut out = String::new();
    for cat in [
        "Undefined",
        "Radio",
        "Television",
        "Military",
        "Amateur",
        "Bandit",
        "Emergency",
        "Other",
    ] {
        let mut keys: Vec<(i32, &String)> = names
            .get_channel_list(cat)
            .map(|m| m.iter().map(|(k, v)| (*k, v)).collect())
            .unwrap_or_default();
        keys.sort();
        let fs: Vec<String> = keys
            .iter()
            .map(|(k, v)| {
                if v.as_str() == EBS_NAME {
                    "EBS".to_string()
                } else {
                    k.to_string()
                }
            })
            .collect();
        let _ = writeln!(out, "R\t{cat}\t{}\t{}", fs.len(), fs.join(","));
    }
    for (&id, info) in &dictionary.items {
        if id < 0 {
            continue;
        }
        let valid = if info.obsolete || info.removed {
            "invalid"
        } else {
            "valid"
        };
        let _ = write!(out, "{id}\t{}\t{valid}\t", info.full_type);
        let mut rand = RandAbstract::new(CountingRandom {
            r: java::Random::new(i64::from(id)),
            n: 0,
        });
        let d = factory.create_draws(id, &mut rand)?;
        let n = rand.rand.n;
        let Some(d) = d else {
            let _ = writeln!(out, "null\t{n}");
            continue;
        };
        let class = d.class.class_name().unwrap_or("null");
        let extra = if let Some((h, m)) = d.alarm {
            format!("{h}:{m}")
        } else if let Some(p) = &d.palette {
            p.clone()
        } else if let Some((presets, channel)) = d.radio {
            if presets > 0 {
                format!("p{presets}")
            } else {
                channel.to_string()
            }
        } else if let Some(m) = &d.map_id {
            m.clone()
        } else {
            "-".to_string()
        };
        let _ = writeln!(
            out,
            "{class}\t{n}\t{}\t{}\t{}\t{extra}",
            d.id, d.key_id, d.model_index
        );
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("itemcreate") if a.len() == 4 => itemcreate(Path::new(&a[2]), Path::new(&a[3])),
        Some("chunkload" | "chunkload-edge") if a.len() == 11 => {
            chunkload(Path::new(&a[2]), Path::new(&a[3]), &a[4..])
        }
        _ => return None,
    })
}
