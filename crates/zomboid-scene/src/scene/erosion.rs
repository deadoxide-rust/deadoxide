//! The erosion of the chunks that come in: `ErosionMain.LoadGridsquare` and `ChunkLoaded` of
//! zombie.iso.IsoChunk.doLoadGridsquare. It turns the map's placeholder trees and bushes (sprites without a picture)
//! into the trees and bushes that are seen, and grows plants, cracks and vines.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::erosion::erosion_data::load_rands;
use zomboid_engine::zombie::erosion::erosion_main::{ErosionMain, ErosionOptions};
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::iso::server_map::ServerMap;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::iso::worldgen::world_gen_params::WorldGenParams;
use zomboid_engine::zombie::lua::lua_manager::LuaManager;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;

use super::{vfs, Scene};

/// What the erosion of a world starts from beside its save: the world's options and clock.
pub struct ErosionStart {
    pub sandbox: SandboxOptions,
    pub clock: GameTime,
    /// The state the world's loot tables are read from, for WorldGen to read before (None: it makes its own)
    pub lua: Option<Rc<LuaManager>>,
}

pub(super) struct Erosion {
    main: ErosionMain,
    clock: GameTime,
    file: PathBuf,
    /// The text of the save's `erosion.ini` as last seen
    ini: Option<String>,
}

fn read_ini(file: &Path) -> Option<String> {
    let bytes = vfs::read(file).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl Erosion {
    /// zombie.erosion.ErosionGlobals.Boot, on the thread that loads the chunks.
    pub(super) fn boot(
        root: &Path,
        save: &Path,
        params: &WorldGenParams,
        start: ErosionStart,
        world: &mut IsoWorld,
    ) -> anyhow::Result<Self> {
        let int = |name: &str| {
            let v = start.sandbox.get_int(name);
            v.ok_or_else(|| anyhow::anyhow!("no sandbox option {name}"))
        };
        let options = ErosionOptions {
            erosion_speed: int("ErosionSpeed")?,
            erosion_days: int("ErosionDays")?,
            time_since_apo: int("TimeSinceApo")?,
            temperature_modifier: int("Temperature")?,
        };
        let file = save.join("erosion.ini");
        let ini = read_ini(&file);
        let rands = load_rands(root).map_err(|e| anyhow::anyhow!(e))?;
        let mut main = ErosionMain::new(
            options,
            ini.as_deref(),
            &start.clock,
            &mut world.sprites,
            &world.alias,
            rands,
        );
        main.set_debug();
        main.set_single_player(params.clone());
        Ok(Erosion {
            main,
            clock: start.clock,
            file,
            ini,
        })
    }

    /// Takes the erosion clock the session wrote since the last chunks.
    pub(super) fn follow_session(&mut self) {
        let now = read_ini(&self.file);
        if now.is_some() && now != self.ini {
            if let Some(ini) = &now {
                self.main.follow_ini(ini, &self.clock);
            }
            self.ini = now;
        }
    }

    /// The erosion of the chunks `come`, among them and `around` (a wall's outer side can be in the next chunk).
    /// Those that may differ from their files now.
    pub(super) fn load_chunks(
        &mut self,
        come: &mut Vec<IsoChunk>,
        around: &mut Vec<IsoChunk>,
        kept: &HashSet<(i32, i32)>,
        sprites: &mut IsoSpriteManager,
        alias: &TilePropertyAliasMap,
    ) -> Vec<(i32, i32)> {
        let work: Vec<_> = (come.iter_mut())
            .filter(|c| !kept.contains(&(c.wx, c.wy)))
            .filter_map(|c| Some(((c.wx, c.wy), self.squares_to_do(c, sprites)?)))
            .collect();
        if work.is_empty() {
            return Vec::new();
        }
        let order: Vec<_> = (come.iter().chain(around.iter()))
            .map(|c| (c.wx, c.wy))
            .collect();
        let first = come.len();
        let mut map = ServerMap::new();
        for c in come.drain(..).chain(around.drain(..)) {
            map.add_chunk(c);
        }
        map.set_all_cells_loaded();
        for ((wx, wy), places) in &work {
            for at in places {
                let done = (self.main).load_gridsquare(&self.clock, &mut map, sprites, alias, *at);
                if let Err(e) = done {
                    log::error!("erosion at {at:?}: {e}");
                }
            }
            if let Err(e) = self.main.load_chunk(&mut map, *wx, *wy) {
                log::error!("erosion of chunk {wx},{wy}: {e}");
            }
        }
        for (i, key) in order.iter().enumerate() {
            if let Some(c) = map.chunks.remove(key) {
                if i < first {
                    come.push(c);
                } else {
                    around.push(c);
                }
            }
        }
        work.into_iter().map(|(key, _)| key).collect()
    }

    /// zombie.iso.IsoChunk.doLoadGridsquare: the squares `ErosionMain.LoadGridsquare` is called for, those with objects
    /// (it does nothing above the ground); None when it would change nothing.
    fn squares_to_do(
        &self,
        chunk: &mut IsoChunk,
        sprites: &IsoSpriteManager,
    ) -> Option<Vec<(i32, i32, i32)>> {
        chunk.change_squares(|sq| {
            sq.recalc_properties(sprites);
            // the chunk reader keeps what the file has of the square beside it
            if sq.erosion.is_none() {
                let read = sq.save.as_mut().map(|s| std::mem::take(&mut s.erosion));
                sq.erosion = read.map(Box::new);
            }
        });
        let stamp = &chunk.erosion;
        let mut changes = stamp.e_tick_stamp < self.main.e_ticks || stamp.epoch != self.main.epoch;
        let mut places = Vec::new();
        for x in 0..8 {
            for y in 0..8 {
                let sq = chunk.get_grid_square(x, y, 0);
                if let Some(sq) = sq.filter(|s| !s.objects.is_empty()) {
                    places.push((sq.x, sq.y, sq.z));
                    changes |= !sq.erosion.as_ref().is_some_and(|e| e.init);
                }
            }
        }
        changes.then_some(places)
    }
}

impl Scene {
    /// The game's date for the seasons of the chunks that come in.
    pub fn set_erosion_clock(&mut self, clock: GameTime) {
        let stream = self.state.as_mut().and_then(|s| s.stream.as_mut());
        if let Some(e) = stream.and_then(|s| s.erosion.as_mut()) {
            e.clock = clock;
        }
    }
}
