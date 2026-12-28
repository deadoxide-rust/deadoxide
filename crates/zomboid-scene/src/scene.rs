//! Window-free scene: turns real cells into sprite instances (world-pixel rects + atlas UVs) and a collision grid.
use crate::sim::{
    Collision, BLOCK, EDGE_N, EDGE_W, HOPPABLE, SOLID, SOLID_TRANS, WATER, WINDOW, WINDOW_N,
    WINDOW_W,
};
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use zomboid_content::atlas::{
    build_atlas_and_catalog_from_shared, build_atlas_from, pack_order, Atlas, AtlasDelta,
    AtlasPatch, SharedDecodedPages, StreamAlpha, TextureCatalog,
};
use zomboid_content::pack::PackFile;
#[cfg(test)]
use zomboid_content::tiledefs::TileDefs;
use zomboid_engine::java;
use zomboid_engine::vfs;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::entity::game_entity_factory;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::iso::areas::isoregion::iso_region_worker::{
    calculate_square_flags, IsoRegionWorker, SquareChange,
};
use zomboid_engine::zombie::iso::cell_loader::{self, LoadContext};
use zomboid_engine::zombie::iso::chunk_save::{ChunkSave, SaveLoadContext};
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_map::START_CHUNK_GRID_WIDTH;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_grid_square::{
    line_clear, GetSquare, IsoGridSquare, TestResults,
};
use zomboid_engine::zombie::iso::iso_meta_grid::AlarmSettings;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::iso_object::ObjectKind;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::SpriteRef;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType;
use zomboid_engine::zombie::iso::streaming_window::ChunkWindow;
use zomboid_engine::zombie::iso::worldgen::runtime::WorldGenRuntime;
use zomboid_engine::zombie::iso::worldgen::world_gen_chunk::WorldGenCell;
use zomboid_engine::zombie::iso::worldgen::world_gen_params::WorldGenParams;
use zomboid_engine::zombie::iso::worldgen::zones::world_gen_zone::WorldGenZone;
use zomboid_engine::zombie::iso::zones::zone::Zone;
use zomboid_engine::zombie::iso::zones::zone_geometry_type::ZoneGeometryType;
use zomboid_engine::zombie::modding::loaded_mods;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
pub mod blood;
mod construction_zones;
mod context_path;
pub mod corpses;
mod double_door;
pub mod erosion;
#[path = "fbo_render_info.rs"]
mod fbo_render_info;
mod garage;
pub mod locks;
pub mod metal_barricade;
mod native_export;
mod native_transaction;
mod object_picker;
mod player_square;
pub mod population;
pub mod population_geometry;
pub mod puddles;
pub mod snow;
mod vehicle_obstruction;
mod zombie_thump;
pub use fbo_render_info::{
    FboDepthUsage, FboRenderChunk, FboRenderSprite, FboSpriteIdentity, SpriteLight,
    StaticRenderFlags, StaticRenderInfo, StaticRenderInfoCache, StaticRenderLayer,
};
pub use native_export::NativeInteractionExport;
pub use native_transaction::NativePlayerUpdate;

/// Instance layout matches the shader: rect (x,y,w,h in world px), uv (u0,v0,u1,v1), atlas layer.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub layer: f32,
}

/// Fallback depth texture for an individual rendered sprite. The renderer
/// resolves an original sprite-specific depth map before using this preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpriteDepthKind {
    Floor,
    WallN,
    WallW,
    WallNW,
    WallSE,
    NDoorFrame,
    WDoorFrame,
    Default,
    Tree,
    WorldItem,
}

pub struct Scene {
    pub atlas: Atlas,
    /// Only the asynchronous GPU consumer uses partial CPU atlas storage.
    stream_alpha: Option<StreamAlpha>,
    pub instances: Vec<Instance>,
    /// instance index where each level starts (len = levels + 1)
    pub level_ranges: Vec<u32>,
    /// World z corresponding to the first entry in level_ranges.
    pub min_level: i32,
    pub unresolved: u64,
    pub collision: Collision,
    /// per instance: (gx, gy, z, room_id), parallel to `instances` (used by `retain_room`)
    pub meta: Vec<(i32, i32, i32, i32)>,
    /// Original renderFloor classification, including the owning object's overlays and attachments.
    /// Parallel to instances and meta; preserved by streaming and room filtering.
    pub floor_pass: Vec<bool>,
    /// Fallback depth kind of the actual drawn sprite, parallel to instances.
    pub depth_kind: Vec<SpriteDepthKind>,
    /// room id of every square that has one (room_id >= 0)
    pub rooms: std::collections::HashMap<(i32, i32, i32), i32>,
    pub clear: [f32; 3],
    /// Present for scenes built by `load_region`.
    pub state: Option<SceneState>,
    /// Per-chunk presentation cache, maintained like IsoChunk.doLoadGridsquare.
    /// (the World Streamer's scene and the foreground hold the same ones)
    presentations: HashMap<(i32, i32), Arc<ChunkPresentation>>,
    /// Foreground-only global painter order, cached by (z, chunk row).
    presentation_bands: PresentationBands,
    /// Only these chunks can differ after the last completed WorldStreamer job.
    stream_touched: HashSet<(i32, i32)>,
    interaction_dirty: HashSet<(i32, i32)>,
    blood: blood::Blood,
    /// IsoRegions.regionWorker with the save's regions (read at the first change), and its files not written yet
    iso_regions: Option<IsoRegionWorker>,
    iso_region_files: BTreeMap<String, Vec<u8>>,
    /// Metadata revisions are independent of the global flat instance offsets.
    fbo_revision_clock: u64,
    fbo_revision_base: u64,
    fbo_chunk_revisions: HashMap<(i32, i32), u64>,
    /// Append-only atlas changes, transferred separately from IsoChunk objects.
    pending_atlas_delta: AtlasDelta,
    /// Pending wgpu uploads; texture extent changes require a full rebind.
    pub gpu_atlas_patches: Vec<AtlasPatch>,
    pub gpu_atlas_full: bool,
}

pub const TILE_W: i32 = 128;
pub const TILE_H: i32 = 64;
pub const LEVEL_PX: i32 = 192;

/// zombie.iso.IsoGridSquare.CalculateCollide: collect the measured static square flags.
/// Doors, windows, stairs and dynamic objects still need their own collision rules.
fn collision_flags(has: impl Fn(&str) -> bool) -> u16 {
    let mut flags = 0;
    if has("solid") || has("solidtrans") {
        flags |= BLOCK;
    }
    if has("solid") {
        flags |= SOLID;
    }
    if has("solidtrans") {
        flags |= SOLID_TRANS;
    }
    if has("water") {
        flags |= WATER;
    }
    if ["windowN", "windowW", "WindowN", "WindowW"]
        .iter()
        .any(|prop| has(prop))
    {
        flags |= WINDOW;
    }
    if has("windowN") || has("WindowN") {
        flags |= WINDOW_N;
    }
    if has("windowW") || has("WindowW") {
        flags |= WINDOW_W;
    }
    if has("HoppableN") || has("HoppableW") {
        flags |= HOPPABLE;
    }
    if has("collideN") {
        flags |= EDGE_N;
    }
    if has("collideW") {
        flags |= EDGE_W;
    }
    flags
}

/// The same mapping over raw `.tiles.txt` properties (the synthetic oracle tests use it).
#[cfg(test)]
fn tile_collision_flags(defs: &TileDefs, name: &str) -> u16 {
    collision_flags(|prop| defs.has(name, prop))
}

/// Isometric world-pixel position of the top vertex of tile (gx, gy) on level z.
pub fn iso(gx: f32, gy: f32, z: i32) -> [f32; 2] {
    [
        (gx - gy) * (TILE_W as f32 / 2.0),
        (gx + gy) * (TILE_H as f32 / 2.0) - (z * LEVEL_PX) as f32,
    ]
}

impl Scene {
    /// `SceneState::remember_seen` of the loaded world (none loaded: 0).
    pub fn remember_seen(&mut self, squares: &[(i32, i32, i32)]) -> usize {
        self.state.as_mut().map_or(0, |s| s.remember_seen(squares))
    }

    /// Revision of static FBO metadata for a world chunk (8x8 squares).
    /// Compare only within this Scene; global instance indices may move even
    /// when a chunk's revision stays unchanged. A key outside the resident
    /// dependency halo returns 0 and must not be cached; a reloaded chunk
    /// always receives a new revision. Worker-side edits take effect here
    /// upon publication to the foreground Scene.
    pub fn fbo_chunk_revision(&self, wx: i32, wy: i32) -> u64 {
        if let Some(&revision) = self.fbo_chunk_revisions.get(&(wx, wy)) {
            return revision;
        }
        if self
            .state
            .as_ref()
            .is_some_and(|s| Self::fbo_chunk_in_halo(s, wx, wy))
        {
            self.fbo_revision_base
        } else {
            0
        }
    }

    fn fbo_chunk_in_halo(state: &SceneState, wx: i32, wy: i32) -> bool {
        if state.chunk_index.contains_key(&(wx, wy)) {
            return true;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let (Some(x), Some(y)) = (wx.checked_add(dx), wy.checked_add(dy)) {
                    if state.chunk_index.contains_key(&(x, y)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn next_fbo_revision(&mut self) -> u64 {
        self.fbo_revision_clock = self
            .fbo_revision_clock
            .checked_add(1)
            .expect("FBO metadata revision exhausted");
        self.fbo_revision_clock
    }

    fn invalidate_all_fbo_chunks(&mut self) {
        self.fbo_revision_base = self.next_fbo_revision();
        self.fbo_chunk_revisions.clear();
    }

    fn invalidate_fbo_chunks(
        &mut self,
        touched: &HashSet<(i32, i32)>,
        changed: &HashSet<(i32, i32)>,
    ) {
        if touched.is_empty() && changed.is_empty() {
            return;
        }
        let revision = self.next_fbo_revision();
        // `touched` already includes presentation dependencies; only expand
        // actual object/chunk changes for the FBO's seam and roof lookups.
        for &key in touched {
            self.fbo_chunk_revisions.insert(key, revision);
        }
        for &(wx, wy) in changed {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let (Some(x), Some(y)) = (wx.checked_add(dx), wy.checked_add(dy)) {
                        self.fbo_chunk_revisions.insert((x, y), revision);
                    }
                }
            }
        }
        // Keep revisions bounded by the current window and its dependency
        // halo, even after visiting thousands of distinct chunks.
        if let Some(state) = self.state.as_ref() {
            self.fbo_chunk_revisions
                .retain(|&(wx, wy), _| Self::fbo_chunk_in_halo(state, wx, wy));
        } else {
            self.fbo_chunk_revisions.clear();
        }
    }

    /// Enable after the complete initial color texture has been uploaded.
    /// Subsequent deltas are uploaded by the caller before publication.
    pub fn enable_gpu_atlas_deltas(&mut self) {
        if self.stream_alpha.is_none() || !self.atlas.rgba.is_empty() {
            self.stream_alpha = Some(StreamAlpha::take_pixels(&mut self.atlas));
        }
    }

    pub fn atlas_alpha_hit(&self, layer: u32, x: u32, y: u32) -> bool {
        if let Some(alpha) = &self.stream_alpha {
            return alpha.hit(&self.atlas, layer, x, y);
        }
        let a = &self.atlas;
        if layer >= a.layers || x >= a.width || y >= a.height {
            return false;
        }
        let i = ((layer as usize * a.height as usize + y as usize) * a.width as usize + x as usize)
            * 4
            + 3;
        a.rgba.get(i).is_some_and(|v| *v != 0)
    }

    /// Instance for a solid marker (the reserved `__player` atlas block) standing at tile (x, y).
    pub fn marker(&self, name: &str, x: f32, y: f32, z: i32) -> Instance {
        let s = self.atlas.sprites[name];
        let (aw, ah) = (self.atlas.width as f32, self.atlas.height as f32);
        let p = iso(x, y, z);
        let (w, h) = (24.0, 96.0);
        Instance {
            rect: [p[0] - w / 2.0, p[1] - h, w, h], // iso() of a fractional position is already the tile centre = feet
            uv: [
                (s.ax as f32 + 1.0) / aw,
                (s.ay as f32 + 1.0) / ah,
                (s.ax as f32 + 7.0) / aw,
                (s.ay as f32 + 7.0) / ah,
            ],
            layer: s.layer as f32,
        }
    }
}

/// Collision flags of one object's sprite, read from the properties the ported tile-definition loader derived
/// (`IsoWorld.LoadTileDefinitions`), e.g. `WallN` implies `collideN` there.
fn sprite_collision_flags(world: &IsoWorld, spr: SpriteRef) -> u16 {
    let p = &world.sprites.sprite(spr).properties;
    collision_flags(|name| match IsoFlagType::from_string(name) {
        IsoFlagType::MAX => p.has_str(&world.alias, name),
        f => p.has(f) || p.has_str(&world.alias, name),
    })
}

/// zombie.iso.IsoGridSquare.renderFloorInternal: a solidfloor or RL_FLOOR
/// sprite is drawn in the floor pass, before any standing characters on that level.
/// Overlay/attached sprites are drawn by their owner's render call.
fn sprite_in_floor_pass(
    sprite: &zomboid_engine::zombie::iso::sprite::iso_sprite::IsoSprite,
) -> bool {
    sprite.solidfloor
        || sprite.render_layer == zomboid_engine::zombie::iso::sprite::iso_sprite::RL_FLOOR
}

fn object_in_floor_pass(
    world: &IsoWorld,
    object: &zomboid_engine::zombie::iso::iso_object::IsoObject,
) -> bool {
    object
        .sprite
        .is_none_or(|s| sprite_in_floor_pass(world.sprites.sprite(s)))
}

/// zombie.iso.sprite.IsoSprite.setupTileDepth/setupTileDepthWall and
/// zombie.tileDepth.TileDepthModifier.setupWallDepth: owner exceptions and
/// fallback presets. Assigned depth textures take precedence at render time.
fn sprite_depth_kind(
    sprite: &zomboid_engine::zombie::iso::sprite::iso_sprite::IsoSprite,
    owner: &ObjectKind,
) -> SpriteDepthKind {
    use IsoFlagType as F;
    use IsoObjectType as T;
    use SpriteDepthKind as D;
    let p = &sprite.properties;
    match owner {
        ObjectKind::IsoTree(_) => return D::Tree,
        ObjectKind::IsoWorldInventoryObject => return D::WorldItem,
        _ => {}
    }
    if p.has(F::solidfloor)
        || sprite.solidfloor
        || p.has(F::FloorOverlay)
        || sprite.render_layer == zomboid_engine::zombie::iso::sprite::iso_sprite::RL_FLOOR
    {
        return D::Floor;
    }
    // FBORenderCell.renderMinusFloor_DoorOrWall selects SE, NW, W, then N.
    if p.has(F::WallSE) {
        return D::WallSE;
    }
    if sprite.cut_w && sprite.cut_n {
        return D::WallNW;
    }
    let west = sprite.cut_w || matches!(sprite.tile_type, T::doorFrW | T::doorW);
    let north = sprite.cut_n || matches!(sprite.tile_type, T::doorFrN | T::doorN);
    let window_n = p.has(F::windowN) || matches!(owner, ObjectKind::IsoWindowFrame { north: true });
    let window_w =
        p.has(F::windowW) || matches!(owner, ObjectKind::IsoWindowFrame { north: false });
    let direction = if west {
        Some(false)
    } else if north || window_n {
        Some(true)
    } else if window_w || (p.has(F::WallOverlay) && p.has(F::attachedW)) {
        Some(false)
    } else if p.has(F::WallOverlay) && p.has(F::attachedN) {
        Some(true)
    } else {
        None
    };
    match direction {
        Some(true) if p.has(F::DoorWallN) && !p.has(F::doorN) => D::NDoorFrame,
        Some(false) if p.has(F::DoorWallW) && !p.has(F::doorW) => D::WDoorFrame,
        Some(true) => D::WallN,
        Some(false) => D::WallW,
        None => D::Default,
    }
}

/// The depth kind of the `k`th sprite of `object` (main, overlay, attached): what is attached to a wall is drawn with the
/// wall's shaper, so it takes the depth of the wall (`IsoSprite.setupTileDepthWall`), whatever its own flags say.
fn drawn_depth_kind(
    world: &IsoWorld,
    object: &zomboid_engine::zombie::iso::iso_object::IsoObject,
    k: usize,
    spr: SpriteRef,
) -> SpriteDepthKind {
    let sprite = world.sprites.sprite(spr);
    let own = usize::from(object.sprite.is_some()) + usize::from(overlay_sprite(object).is_some());
    let owner = object
        .sprite
        .filter(|_| k >= own)
        .map_or((false, false), |s| {
            fbo_render_info::wall_sides(world.sprites.sprite(s))
        });
    match fbo_render_info::sprite_light(sprite, false, owner) {
        SpriteLight::OnWallN if owner == (false, true) => SpriteDepthKind::WallN,
        SpriteLight::OnWallW if owner == (true, false) => SpriteDepthKind::WallW,
        SpriteLight::OnWallN | SpriteLight::OnWallW | SpriteLight::OnWallNW => {
            SpriteDepthKind::WallNW
        }
        _ => sprite_depth_kind(sprite, &object.kind),
    }
}

/// zombie.iso.IsoObject.overlaySprite: so far only objects loaded from a save carry one (loot spawning, which sets it
/// on new chunks, is not ported). Its `overlaySpriteColor` tint is not applied.
fn overlay_sprite(o: &zomboid_engine::zombie::iso::iso_object::IsoObject) -> Option<SpriteRef> {
    o.save.as_ref().and_then(|s| s.overlay_sprite)
}

/// World seed used until the client reads `map_worldgen.bin` of a save or creates worlds itself: the Java hash of
/// the oracle's seed text "DeadOxideOracle", so basements match the reference server world.
const WORLD_SEED: i64 = -1594728997;

struct RegionGrid<'a>(std::collections::HashMap<(i32, i32, i32), &'a IsoGridSquare>);
impl GetSquare for RegionGrid<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.get(&(x, y, z)).copied()
    }
}

/// Load cells `x0..=x1` x `y0..=y1` (cell coordinates) into one scene in global painter's order.
/// Squares and objects come from the direct port (`zomboid-engine`): `CellLoader.LoadCellBinaryChunk` per chunk, so
/// object order, overlays, open curtains, removed trees and table stacking are the original's. `Rand` is seeded with a
/// fixed value here; random fields (locks, tints) are therefore the same on every run and tints are not drawn yet.
pub fn load_region(root: &Path, x0: i32, y0: i32, x1: i32, y1: i32) -> Result<Scene> {
    load_region_from_save(root, None, x0, y0, x1, y1)
}

/// What chunk loading reads from a save folder (`Saves/<mode>/<name>`).
struct SaveFiles {
    dir: std::path::PathBuf,
    dictionary: DictionaryData,
    scripts: Arc<ScriptManager>,
    recorded_media: RecordedMedia,
    recorded_media_lua: String,
    /// The item factory of the streamed chunk loads, made by the first
    item_factory:
        Option<zomboid_engine::zombie::inventory::inventory_item_factory::ItemFactoryTables>,
    /// The item scripts' lookups of the new chunks' loot, made by the first
    script_lookups: Option<zomboid_engine::zombie::inventory::runtime::world::ScriptLookups>,
    /// The components of the map's entities (workbenches), by sprite
    entities: std::cell::RefCell<game_entity_factory::MadeEntities>,
    construction_zones: std::result::Result<Option<construction_zones::ConstructionZones>, String>,
    native_baseline: std::result::Result<
        std::collections::BTreeMap<std::path::PathBuf, native_transaction::Stamp>,
        String,
    >,
}

impl SaveFiles {
    fn open(root: &Path, dir: &Path, scripts: Arc<ScriptManager>) -> Result<Self> {
        let native_baseline = native_transaction::scan(dir);
        let zone_path = dir.join("map_zone.bin");
        let construction_zones = if zone_path.is_file() {
            vfs::read(&zone_path)
                .map_err(|e| e.to_string())
                .and_then(construction_zones::ConstructionZones::load)
                .map(Some)
        } else {
            Ok(None)
        };
        let read =
            |p: std::path::PathBuf| vfs::read(&p).map_err(|e| anyhow!("{}: {e}", p.display()));
        let dictionary =
            DictionaryData::load_from_byte_buffer(&read(dir.join("WorldDictionary.bin"))?)
                .map_err(|e| anyhow!("WorldDictionary.bin: {e}"))?;
        // A save without recorded_media.bin: RecordedMedia.load logs and keeps an empty table.
        let recorded_media = match read(dir.join("recorded_media.bin")) {
            Ok(b) => RecordedMedia::load(&b).map_err(|e| anyhow!("recorded_media.bin: {e}"))?,
            Err(e) => {
                log::warn!("{e}");
                RecordedMedia::default()
            }
        };
        let lua = read(root.join("media/lua/shared/RecordedMedia/recorded_media.lua"))?;
        Ok(SaveFiles {
            dir: dir.to_path_buf(),
            dictionary,
            scripts,
            recorded_media,
            recorded_media_lua: String::from_utf8_lossy(&lua).into_owned(),
            item_factory: None,
            script_lookups: None,
            entities: Default::default(),
            native_baseline,
            construction_zones,
        })
    }

    /// `game_entity_factory::create_iso_entities` for a chunk made now
    fn create_iso_entities(
        &self,
        chunk: &mut IsoChunk,
        sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
        alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
        rand: &mut RandAbstract<java::Random>,
    ) {
        let mut made = self.entities.borrow_mut();
        let known = made.not_ported.len();
        game_entity_factory::create_iso_entities(
            chunk,
            sprites,
            alias,
            &self.scripts,
            &self.dictionary,
            &mut made,
            rand,
        );
        for m in &made.not_ported[known..] {
            log::warn!("a map entity stays without components, not ported: {m}");
        }
    }

    /// zombie.iso.worldgen.WorldGenParams.load: retain seed text and generation bounds from the save.
    fn world_params(dir: &Path) -> Option<WorldGenParams> {
        let data = vfs::read(&dir.join("map_worldgen.bin")).ok()?;
        let (params, err) = WorldGenParams::load(&data);
        if let Some(e) = err {
            log::warn!("map_worldgen.bin: {e}");
        }
        Some(params)
    }
}

/// IsoMetaGrid.registerWorldGenZone: preserve WorldGen-only Rocks and shape from
/// registered map objects. The original uses the first containing zone in registration order.
/// The base map's objects.lua is loaded in map-folder priority order.
fn load_worldgen_zones(root: &Path, map_name: &str) -> Result<Vec<WorldGenZone>> {
    let mut zones = Vec::new();
    for name in IsoMetaGrid::lot_directories(&root.join("media"), map_name) {
        let path =
            loaded_mods::media_path(&root.join("media"), &format!("maps/{name}/objects.lua"));
        let bytes = match vfs::read(&path) {
            Ok(b) => b,
            Err(e) if !path.exists() => {
                log::debug!("no WorldGen zone source {}: {e}", path.display());
                continue;
            }
            Err(e) => return Err(anyhow!("{}: {e}", path.display())),
        };
        for z in zomboid_content::zones::parse_worldgen_zones(&bytes)
            .map_err(|e| anyhow!("{}: {e}", path.display()))?
        {
            let mut shape = Zone::new(&z.name, "WorldGen", z.x, z.y, z.z, z.w, z.h);
            shape.geometry_type = match z.geometry.as_str() {
                "point" => ZoneGeometryType::Point,
                "polyline" => ZoneGeometryType::Polyline,
                "polygon" => ZoneGeometryType::Polygon,
                _ => ZoneGeometryType::Invalid,
            };
            shape.points = z.points;
            shape.polyline_width = z.polyline_width;
            zones.push(WorldGenZone::new(shape, z.rocks));
        }
    }
    Ok(zones)
}

/// Stream an (odd-sided) chunk window around a tile position, following IsoChunkMap's
/// residency semantics. The window spans cell boundaries and never loads a full 32x32 cell.
/// Without --persist-worldgen the session is read-only on disk; the most recent 256 evicted
/// chunks are retained in memory to avoid immediate regeneration when retracing steps.
pub fn load_streaming(
    root: &Path,
    save: Option<&Path>,
    player_x: f32,
    player_y: f32,
    radius: i32,
    persist_worldgen: bool,
) -> Result<Scene> {
    load_streaming_with_cache(
        root,
        save,
        player_x,
        player_y,
        radius,
        persist_worldgen,
        None,
    )
}

pub fn load_streaming_with_cache(
    root: &Path,
    save: Option<&Path>,
    player_x: f32,
    player_y: f32,
    radius: i32,
    persist_worldgen: bool,
    shared: Option<SharedDecodedPages>,
) -> Result<Scene> {
    load_streaming_with_metadata(
        root,
        save,
        player_x,
        player_y,
        radius,
        persist_worldgen,
        shared,
        None,
    )
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
pub fn load_streaming_with_metadata(
    root: &Path,
    save: Option<&Path>,
    player_x: f32,
    player_y: f32,
    radius: i32,
    persist_worldgen: bool,
    shared: Option<SharedDecodedPages>,
    metadata: Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
) -> Result<Scene> {
    load_streaming_with_menu(
        root,
        save,
        player_x,
        player_y,
        radius,
        persist_worldgen,
        shared,
        metadata,
        None,
        None,
    )
}

/// What the menu session's world load already made of the world the scene opens (`MenuSession::world_for_scene`):
/// IsoWorld.metaGrid, and ScriptManager.instance (None: the scene loads its own). The scene's IsoWorld.init then skips the meta grid's steps.
#[derive(Clone)]
pub struct MenuWorld {
    pub scripts: Option<Arc<ScriptManager>>,
    pub meta_grid: zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid,
}

/// `load_streaming_with_metadata` over the menu session's world when there is one.
#[allow(clippy::too_many_arguments)]
pub fn load_streaming_with_menu(
    root: &Path,
    save: Option<&Path>,
    player_x: f32,
    player_y: f32,
    radius: i32,
    persist_worldgen: bool,
    shared: Option<SharedDecodedPages>,
    metadata: Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
    menu: Option<MenuWorld>,
    erosion: Option<erosion::ErosionStart>,
) -> Result<Scene> {
    if cfg!(target_arch = "wasm32") {
        return Err(anyhow!(
            "native streaming requires disk-backed WorldGen (not wasm32)"
        ));
    }
    if persist_worldgen && save.is_none() {
        return Err(anyhow!("stream persistence requires --save"));
    }
    let window = ChunkWindow::for_player(player_x, player_y, radius).map_err(|e| anyhow!(e))?;
    let (x0, y0, x1, y1) = window.cells();
    load_region_from_save_internal(
        root,
        save,
        x0,
        y0,
        x1,
        y1,
        persist_worldgen,
        Some(window),
        shared,
        metadata,
        false,
        menu,
        erosion,
    )
}

/// The render-side copy of a world an `AsyncWorldStreamer` owns: the world, save and window
/// as `load_streaming_with_metadata` makes them, but no chunk, no WorldGen runtime and an atlas of the runtime window
/// sprites only. The caller must accept the worker's first snapshot (every chunk of the window and the full atlas)
/// before using the scene: the original has one loader (zombie.iso.WorldStreamer), so the chunks are read once.
#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
pub fn load_streaming_mirror(
    root: &Path,
    save: Option<&Path>,
    player_x: f32,
    player_y: f32,
    radius: i32,
    persist_worldgen: bool,
    shared: Option<SharedDecodedPages>,
    metadata: Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
    menu: Option<MenuWorld>,
) -> Result<Scene> {
    if cfg!(target_arch = "wasm32") {
        return Err(anyhow!(
            "native streaming requires disk-backed WorldGen (not wasm32)"
        ));
    }
    let window = ChunkWindow::for_player(player_x, player_y, radius).map_err(|e| anyhow!(e))?;
    let (x0, y0, x1, y1) = window.cells();
    load_region_from_save_internal(
        root,
        save,
        x0,
        y0,
        x1,
        y1,
        persist_worldgen,
        Some(window),
        shared,
        metadata,
        true,
        menu,
        None,
    )
}

/// zombie.iso.worldgen: the WorldGen runtime of a world (IsoChunk.LoadBrandNew's generator), made once per loader.
#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn make_worldgen(
    root: &Path,
    params: &WorldGenParams,
    sandbox: &SandboxOptions,
    bounds: (i32, i32, i32, i32),
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    scripts: Arc<ScriptManager>,
    lua: Option<&zomboid_engine::zombie::lua::lua_manager::LuaManager>,
) -> Result<WorldGenRuntime> {
    let stage = std::time::Instant::now();
    let map = "Muldraugh, KY";
    let params = params.clone();
    let runtime = match lua {
        Some(lua) => WorldGenRuntime::from_lua(lua, map, params, sandbox, bounds, sprites, alias),
        None => WorldGenRuntime::from_game(
            root,
            map,
            params,
            sandbox,
            bounds,
            sprites,
            alias,
            Some(scripts),
        ),
    }
    .map_err(|e| anyhow!("initialising WorldGen: {e}"))?;
    log::info!(
        "load timing: WorldGen runtime {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    Ok(runtime)
}

/// Like `load_region`, but as the game opens a save: chunks that the save's `map/<wx>/<wy>.bin` holds are read from it
/// (zombie.iso.IsoChunk.LoadOrCreate → LoadFromDisk), the others run the 2x2
/// WorldGen `LoadBrandNew` pipeline on desktop. A chunk whose file fails to load
/// is regenerated from its map group as `LoadChunk` does after `Blam`. The
/// world seed for basements is the save's (`map_worldgen.bin`).
pub fn load_region_from_save(
    root: &Path,
    save: Option<&Path>,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
) -> Result<Scene> {
    load_region_from_save_internal(
        root, save, x0, y0, x1, y1, false, None, None, None, false, None, None,
    )
}

/// Generate, save and load a region from an existing native save directory.
///
/// This is opt-in: the regular `load_region_from_save` never writes to a player's save.
/// Only newly generated chunks are written. The save must already have its dictionary,
/// sandbox and world metadata; unsupported object state aborts before any chunk is written.
pub fn load_region_from_save_persist(
    root: &Path,
    save: &Path,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
) -> Result<Scene> {
    load_region_from_save_internal(
        root,
        Some(save),
        x0,
        y0,
        x1,
        y1,
        true,
        None,
        None,
        None,
        false,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn load_region_from_save_internal(
    root: &Path,
    save: Option<&Path>,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    persist_worldgen: bool,
    stream_window: Option<ChunkWindow>,
    shared: Option<SharedDecodedPages>,
    metadata: Option<zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata>,
    mirror: bool,
    menu: Option<MenuWorld>,
    erosion: Option<erosion::ErosionStart>,
) -> Result<Scene> {
    let stage = std::time::Instant::now();
    // ScriptManager.instance: one for the save's readers and the world
    let scripts = match menu.as_ref().and_then(|m| m.scripts.clone()) {
        Some(s) => s,
        None => Arc::new(ScriptManager::load(root).map_err(|e| anyhow!(e))?),
    };
    let mut save = save
        .map(|d| SaveFiles::open(root, d, scripts.clone()))
        .transpose()?;
    if persist_worldgen && save.is_none() {
        return Err(anyhow!(
            "persisting WorldGen requires an existing save directory"
        ));
    }
    let factory = save.as_ref().map(|s| {
        InventoryItemFactory::new(
            &s.dictionary,
            &s.scripts,
            s.recorded_media.clone(),
            &s.recorded_media_lua,
        )
    });
    let params = save
        .as_ref()
        .and_then(|s| SaveFiles::world_params(&s.dir))
        .unwrap_or_else(|| WorldGenParams {
            seed: WORLD_SEED as i32,
            ..WorldGenParams::default()
        });
    let world_seed = params.get_seed();
    let mut rand = RandAbstract::new(java::Random::new(
        zomboid_engine::zombie::core::random::pz_seed_generator::seed(1),
    ));
    // zombie.SandboxOptions as its constructor leaves it: declared defaults, then the "Apocalypse" preset.
    let mut sandbox = SandboxOptions::new();
    if let Ok(b) = vfs::read(&root.join("media/lua/shared/Sandbox/Apocalypse.lua")) {
        sandbox.load_game_file(&String::from_utf8_lossy(&b));
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: sandbox.get_int("Alarm").unwrap_or(4),
        alarm_decay: sandbox.get_int("AlarmDecay").unwrap_or(2),
    };
    let saved_basements = save
        .as_ref()
        .filter(|s| s.dir.join("map_basements.bin").is_file())
        .map(|s| vfs::read(&s.dir.join("map_basements.bin")))
        .transpose()?;
    // The menu session's load applied the save's basements, `map_meta.bin` (building keys and room flags included),
    // zones and metacells to its grid. A save without `map_basements.bin` (a new world) gets them from the seed here,
    // which the menu's load does not port: then the scene makes its own.
    let menu = menu.filter(|_| saved_basements.is_some());
    let menu_basements = saved_basements.as_deref().filter(|_| menu.is_some());
    let menu_basements = menu_basements
        .map(zomboid_engine::zombie::basements::Basements::saved_placements)
        .transpose()
        .map_err(|e| anyhow!(e))?;
    let from_menu = menu.is_some();
    let mut world = if let Some(m) = menu {
        let mut world = IsoWorld::from_loaded(root, Some(scripts), m.meta_grid, &|_| true)
            .map_err(|e| anyhow!(e))?;
        world.basement_placements = menu_basements.unwrap_or_default();
        world
    } else {
        IsoWorld::init_with_worldgen_bounds(
            root,
            "Muldraugh, KY",
            &|_| true,
            &alarm,
            saved_basements.is_none().then_some(world_seed),
            (
                params.min_x_cell,
                params.min_y_cell,
                params.max_x_cell,
                params.max_y_cell,
            ),
            Some(scripts),
            &mut rand,
        )
        .map_err(|e| anyhow!(e))?
    };
    // (logged, as the original does: a mod's file can be a bad one)
    if let Err(e) = zomboid_engine::zombie::tile_depth::tile_geometry_file::load(
        root,
        &mut world.sprites,
        &world.alias,
    ) {
        log::warn!("tileGeometry.txt: {e}");
    }
    log::info!(
        "load timing: save files and IsoWorld.init {:.2}s (meta grid from the menu: {from_menu})",
        stage.elapsed().as_secs_f64()
    );
    let stage = std::time::Instant::now();
    if let Some(metadata) = &metadata {
        world.share_metadata(metadata);
        let stats = metadata.stats();
        log::info!("shared world metadata: headers={} header_payload_bytes={} tile_definition_payload_bytes={} header_mismatches={} tile_definition_mismatches={}",
            stats.shared_header_count, stats.shared_header_bytes, stats.shared_tile_definitions_bytes,
            stats.header_mismatches, stats.tile_definition_mismatches);
    }
    if let Some(bytes) = saved_basements.filter(|_| !from_menu) {
        use zomboid_engine::zombie::{basements::Basements, iso::iso_meta_grid::IsoMetaGrid};
        let media = root.join("media");
        let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
        let b =
            Basements::before_load_meta_grid_from_save(&media, &mut world.meta_grid, &dirs, &bytes)
                .map_err(|e| anyhow!(e))?;
        world.log.extend(b.log);
        world.basement_placements = b.basement_placements;
    }
    if let Some(saved) = save.as_ref().filter(|_| !from_menu) {
        let path = saved.dir.join("map_meta.bin");
        if let Ok(bytes) = vfs::read(&path) {
            match world
                .meta_grid
                .load_building_keys(&mut zomboid_engine::java_nio::ByteBuffer::wrap(&bytes))
            {
                Ok(n) => log::info!("loaded {n} original building key identities"),
                Err(e) => log::warn!("cannot read building keys from map_meta.bin: {e}"),
            }
        }
    }
    for l in &world.log {
        log::warn!("{l}");
    }
    log::info!(
        "load timing: basements and building keys {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    // IsoChunk.LoadBrandNew: initialise WorldGen once per world, not once per chunk.
    // The browser's VFS currently cannot supply BiomeMap's file-backed PNG loader. A mirror never generates.
    let worldgen_bounds = (
        world.meta_grid.min_x,
        world.meta_grid.max_x,
        world.meta_grid.min_y,
        world.meta_grid.max_y,
    );
    let mut worldgen = if !cfg!(target_arch = "wasm32") && !mirror {
        Some(make_worldgen(
            root,
            &params,
            &sandbox,
            worldgen_bounds,
            &world.sprites,
            &world.alias,
            world.scripts.clone(),
            erosion.as_ref().and_then(|e| e.lua.as_deref()),
        )?)
    } else {
        None
    };
    let IsoWorld {
        sprites,
        alias,
        tile_definitions,
        meta_grid,
        basement_placements,
        ..
    } = &mut world;
    let mut ctx = LoadContext {
        sprites,
        alias,
        glass_removed_window_sprite_map: &tile_definitions.glass_removed_window_sprite_map,
        smashed_window_sprite_map: &tile_definitions.smashed_window_sprite_map,
        meta_grid,
        rand: &mut rand,
        locked_houses: sandbox.get_int("LockedHouses").unwrap_or(6),
        missing_tiles: Vec::new(),
        lotpack_cache: None,
    };
    let stage = std::time::Instant::now();
    let mut special_zones = load_worldgen_zones(root, "Muldraugh, KY")?;
    log::info!(
        "load timing: WorldGen zones {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let stage = std::time::Instant::now();
    let mut chunks = Vec::new();
    let mut loaded_from_save = 0usize;
    let mut generated_chunks = HashSet::new();
    let mut kept_files = HashSet::new();
    let (mut zmin, mut zmax) = (i32::MAX, i32::MIN);
    // a mirror reads no chunk: the worker's first snapshot brings them
    for cx in x0..=(if mirror { x0 - 1 } else { x1 }) {
        for cy in y0..=y1 {
            if !ctx.meta_grid.is_valid_chunk(cx * 32, cy * 32)
                || (worldgen.is_none() && ctx.meta_grid.get_header(cx, cy).is_none())
            {
                continue;
            }
            for wx in cx * 32..cx * 32 + 32 {
                for wy in cy * 32..cy * 32 + 32 {
                    if stream_window.is_some_and(|w| !w.contains(wx, wy)) {
                        continue;
                    }
                    let from_save = save.as_ref().zip(factory.as_ref()).and_then(|(sv, f)| {
                        let path = sv
                            .dir
                            .join("map")
                            .join(wx.to_string())
                            .join(format!("{wy}.bin"));
                        let data = read_saved_chunk(&path, (wx, wy), &mut kept_files)?;
                        let has_lot_header = ctx.meta_grid.get_header(cx, cy).is_some();
                        let mut sctx = SaveLoadContext {
                            sprites: &mut *ctx.sprites,
                            alias: ctx.alias,
                            dictionary: &sv.dictionary,
                            items: f,
                            meta_grid: &mut *ctx.meta_grid,
                            rand: &mut *ctx.rand,
                            has_lot_header,
                        };
                        match IsoChunk::load_from_disk_or_buffer(&data, wx, wy, &mut sctx) {
                            Ok(ch) => {
                                if persist_worldgen {
                                    let sprites = &*sctx.sprites;
                                    if let Err(e) =
                                        ch.writes_back(sprites, Some(&sv.dictionary))
                                    {
                                        log::warn!("chunk {wx},{wy}: {e}; its file stays as it is");
                                        kept_files.insert((wx, wy));
                                    }
                                }
                                Some(ch)
                            }
                            Err(e) => {
                                log::warn!(
                                    "chunk {wx},{wy} from the save: {e}; created from the map, its file stays as it is"
                                );
                                kept_files.insert((wx, wy));
                                None
                            }
                        }
                    });
                    let mut ch = match from_save {
                        Some(ch) => {
                            loaded_from_save += 1;
                            if let Some(runtime) = worldgen.as_mut() {
                                runtime.register_saved_chunk(&ch);
                            }
                            ch
                        }
                        None => {
                            if !kept_files.contains(&(wx, wy)) {
                                generated_chunks.insert((wx, wy));
                            }
                            let mut errors = Vec::new();
                            let mut ch = match worldgen.as_mut() {
                                Some(runtime) => runtime
                                    .load_brand_new(
                                        wx,
                                        wy,
                                        &mut ctx,
                                        WorldGenCell {
                                            world_x: 0,
                                            world_y: 0,
                                        },
                                        &mut special_zones,
                                        &mut errors,
                                    )
                                    .map_err(|e| anyhow!("WorldGen at {wx},{wy}: {e}"))?,
                                None => {
                                    let mut ch = IsoChunk::new(wx, wy);
                                    cell_loader::load_cell_binary_chunk(
                                        &mut ctx,
                                        wx,
                                        wy,
                                        &mut ch,
                                        &mut errors,
                                    );
                                    ch
                                }
                            };
                            errors.extend(zomboid_engine::zombie::iso::new_map_binary_file::on_new_chunk_loaded(
                                &mut ctx,
                                &root.join("media"),
                                basement_placements,
                                &mut ch,
                            ));
                            for e in errors {
                                log::warn!("chunk {wx},{wy}: {e}");
                            }
                            if let Some(sv) = &save {
                                sv.create_iso_entities(&mut ch, ctx.sprites, ctx.alias, ctx.rand);
                            }
                            ch.population_new = true;
                            #[cfg(not(target_arch = "wasm32"))]
                            if persist_worldgen {
                                crate::new_chunk_loot::make_unexplored(
                                    &mut ch,
                                    ctx.sprites,
                                    ctx.alias,
                                )?;
                            }
                            ch
                        }
                    };
                    // WorldStreamer.DoChunkAlways: a save leaves out the empty squares around objects;
                    // without them the light and the sight stop there.
                    let rand = &mut *ctx.rand;
                    ch.load_in_world_streamer_thread(
                        ctx.sprites,
                        ctx.meta_grid,
                        ctx.alias,
                        &mut |n| rand.next(n),
                    );
                    // ServerMap.ServerCell.RecalcAll2: the post-processors require loaded
                    // neighbours, and freshly created squares inherit this state.
                    ch.set_loaded();
                    ch.shrink_squares();
                    zmin = zmin.min(ch.get_min_level());
                    zmax = zmax.max(ch.get_max_level());
                    chunks.push(ch);
                }
            }
        }
    }
    if chunks.is_empty() && !mirror {
        return Err(anyhow!("no cells in region {x0},{y0}..{x1},{y1}"));
    }
    if chunks.is_empty() {
        (zmin, zmax) = (0, 0);
    }
    log::info!(
        "load timing: {} chunks read or made {:.2}s",
        chunks.len(),
        stage.elapsed().as_secs_f64()
    );
    let stage = std::time::Instant::now();
    let missing = ctx.missing_tiles.len() as u64;
    drop(ctx);
    let mut worldgen_dirty = HashSet::new();
    // IsoChunk.doLoadGridsquare, before IsoChunk.update's blending
    let mut erosion = match (erosion, &save) {
        (Some(start), Some(sv)) if persist_worldgen => Some(erosion::Erosion::boot(
            root, &sv.dir, &params, start, &mut world,
        )?),
        _ => None,
    };
    // the chunks of the save that the erosion changed: written below, because the Lua session reads the files
    let mut eroded = HashSet::new();
    if let Some(e) = erosion.as_mut() {
        let done = e.load_chunks(
            &mut chunks,
            &mut Vec::new(),
            &kept_files,
            &mut world.sprites,
            &world.alias,
        );
        eroded.extend(done.into_iter().filter(|k| !generated_chunks.contains(k)));
        worldgen_dirty.extend(eroded.iter().copied());
        log::info!("load timing: erosion {:.2}s", stage.elapsed().as_secs_f64());
    }
    // IsoChunk.update: after all neighbours in this region have been loaded, run
    // blending handshakes followed by floor attachments on actual scene chunks.
    if let Some(runtime) = worldgen.as_mut() {
        let before = if save.is_some() && stream_window.is_some() {
            saved_worldgen_stamps(&chunks)
        } else {
            HashMap::new()
        };
        runtime
            .postprocess_loaded(&mut chunks, &mut world.sprites, &world.alias)
            .map_err(|e| anyhow!("WorldGen post-processing: {e}"))?;
        worldgen_dirty.extend(
            changed_worldgen_stamps(&chunks, &before).filter(|key| !generated_chunks.contains(key)),
        );
    }
    log::info!(
        "load timing: WorldGen post-processing {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let stage = std::time::Instant::now();
    if save.is_some() {
        log::info!(
            "{loaded_from_save} of {} chunks loaded from the save",
            chunks.len()
        );
    }
    if persist_worldgen {
        let sv = save
            .as_ref()
            .ok_or_else(|| anyhow!("missing save metadata"))?;
        // Preflight every native serialization before touching any file. Only the new chunks and the eroded ones: the
        // others of the save are written by `Scene::save_changed_chunks` once they change.
        let mut ready = Vec::with_capacity(generated_chunks.len());
        for chunk in &chunks {
            let at = (chunk.wx, chunk.wy);
            if generated_chunks.contains(&at) || eroded.contains(&at) {
                let data = chunk
                    .save_to_buffer(&world.sprites, Some(&sv.dictionary))
                    .map_err(|e| anyhow!("saving WorldGen chunk {},{}: {e}", chunk.wx, chunk.wy))?;
                ready.push(((chunk.wx, chunk.wy), data));
            }
        }
        for ((wx, wy), data) in ready {
            let done = if eroded.contains(&(wx, wy)) {
                IsoChunk::rewrite_chunk(&sv.dir, wx, wy, &data)
            } else {
                IsoChunk::save_bytes_to_disk(&sv.dir, wx, wy, &data)
            };
            done.map_err(|e| anyhow!("writing WorldGen chunk {wx},{wy}: {e}"))?;
        }
        log::info!("persisted {} new WorldGen chunks", generated_chunks.len());
    }
    // zombie.iso.IsoGridSquare.RecalcProperties for every square, then the collide matrices over the loaded region.
    for ch in &mut chunks {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                if let Some(sq) = ch.get_grid_square_mut(i % 8, i / 8, z) {
                    sq.recalc_properties(&world.sprites);
                }
            }
        }
    }

    let mut wanted: HashSet<String> = HashSet::new();
    for ch in &chunks {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                    continue;
                };
                for o in &sq.objects {
                    for s in o
                        .sprite
                        .iter()
                        .chain(overlay_sprite(o).iter())
                        .chain(o.attached_anim_sprite.iter().flatten())
                    {
                        wanted.extend(world.sprites.sprite(*s).name.clone());
                    }
                    // Both states must already be in the atlas at the animation event.
                    let alternatives = match &o.kind {
                        ObjectKind::IsoDoor(d) => [d.open_sprite, d.closed_sprite, None, None],
                        ObjectKind::IsoThumpable(d) => [d.open_sprite, d.closed_sprite, None, None],
                        ObjectKind::IsoWindow(w) => [
                            w.open_sprite,
                            w.closed_sprite,
                            w.smashed_sprite,
                            w.glass_removed_sprite,
                        ],
                        ObjectKind::IsoCurtain(c) => [c.open_sprite, c.closed_sprite, None, None],
                        _ => [None; 4],
                    };
                    for s in alternatives
                        .into_iter()
                        .flatten()
                        .chain(double_door::counterpart_sprite(&world, o))
                    {
                        wanted.extend(world.sprites.sprite(s).name.clone());
                    }
                }
            }
        }
    }
    // Runtime-added window objects use fixed original tile families.
    wanted.extend(window_runtime_sprite_names());
    log::info!(
        "load timing: properties and wanted sprites {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let stage = std::time::Instant::now();
    // Texture packs through the engine's file access (disk natively, the mounted files in the browser), 2x packs first.
    let pack_dir = root.join("media").join("texturepacks");
    let mut names: Vec<String> = vfs::read_dir(&pack_dir)?
        .into_iter()
        .filter(|n| n.ends_with(".pack"))
        .collect();
    names.sort_by_key(|n| pack_order(n));
    // the mods' packs first: the first pack of a name wins, and the game loads them before its own
    let mods = loaded_mods::of(root);
    let of_mods = mods.packs.iter();
    let of_mods = of_mods.map(|(_, p)| p.to_string_lossy().into_owned());
    let names = of_mods.chain(names).collect::<Vec<_>>();
    let mut packs = names.into_iter().map(|n| {
        // (a mod's is a whole path, which `join` keeps)
        let p = pack_dir.join(&n);
        // In the browser a pack is dropped from memory once read.
        match vfs::take(&p) {
            Some(bytes) => Ok(PackFile::from(bytes)),
            None => PackFile::open(&p),
        }
        .map(|file| (n, file))
        .map_err(|e| e.to_string())
    });
    let (mut atlas, texture_catalog) = if stream_window.is_some() {
        let (atlas, catalogue) =
            build_atlas_and_catalog_from_shared(&mut packs, &wanted, 8192, 8192, &pack_dir, shared)
                .map_err(|e| anyhow!(e))?;
        (atlas, Some(catalogue))
    } else {
        (
            build_atlas_from(&mut packs, &wanted, 8192, 8192).map_err(|e| anyhow!(e))?,
            None,
        )
    };
    // Reserve stable UV space for incremental streaming. Fixed-region scenes
    // retain their compact atlas and deterministic screenshot representation.
    if stream_window.is_some() {
        atlas.reserve_height(2048);
    }
    log::info!("load timing: atlas {:.2}s", stage.elapsed().as_secs_f64());
    // The live streamer retains the world, RNG, save dictionary and WorldGen instance.
    // Legacy fixed-region scenes discard these temporary loading resources.
    drop(factory);
    let vehicle_obstruction = match &save {
        Some(save) => vehicle_obstruction::VehicleObstruction::load(
            save,
            [
                world.meta_grid.min_x as f32 * 256.,
                world.meta_grid.min_y as f32 * 256.,
            ],
        )?,
        None => Default::default(),
    };
    let stream = stream_window.map(|window| WorldStreamState {
        root: root.to_path_buf(),
        save: save.take(),
        rand,
        locked_houses: sandbox.get_int("LockedHouses").unwrap_or(6),
        blood_lifespan: sandbox.get_int("BloodSplatLifespanDays").unwrap_or(0),
        window,
        persist_worldgen,
        zones: special_zones,
        lotpack_cache: None,
        texture_catalog,
        parked: HashMap::new(),
        parking_order: VecDeque::new(),
        dirty: worldgen_dirty,
        pending_save: HashSet::new(),
        own_chunks: generated_chunks,
        erosion,
        waiting_changes: HashMap::new(),
        kept_files,
    });
    let chunk_index = chunks
        .iter()
        .enumerate()
        .map(|(i, ch)| ((ch.wx, ch.wy), i))
        .collect();
    #[cfg(not(target_arch = "wasm32"))]
    let vehicles = {
        let mut loaded = Vec::new();
        if let Some(sf) = save.as_ref() {
            let db_path = sf.dir.join("vehicles.db");
            if db_path.is_file() {
                if let Ok(store) =
                    zomboid_engine::zombie::vehicles::vehicles_db2::SqlStore::open(&db_path)
                {
                    let wx0 = x0 * 32;
                    let wy0 = y0 * 32;
                    let wx1 = (x1 + 1) * 32 - 1;
                    let wy1 = (y1 + 1) * 32 - 1;
                    if let Ok(rows) = store.load_rect(wx0, wy0, wx1, wy1) {
                        let factory = InventoryItemFactory::new(
                            &sf.dictionary,
                            &sf.scripts,
                            sf.recorded_media.clone(),
                            &sf.recorded_media_lua,
                        );
                        for row in rows {
                            if let Ok(veh) = row.load_vehicle(&factory) {
                                loaded.push((row.id, veh));
                            }
                        }
                    }
                }
            }
        }
        loaded
    };
    #[cfg(target_arch = "wasm32")]
    let vehicles = Vec::new();
    let state = SceneState {
        world,
        chunks,
        chunk_index,
        bounds: (x0, y0, x1, y1),
        levels: (zmin, zmax),
        missing,
        loaded_from_save,
        worldgen,
        stream,
        fixed_save: save,
        vehicle_obstruction,
        snow: Default::default(),
        puddles: Default::default(),
        vehicles,
    };
    let mut scene = Scene {
        atlas,
        stream_alpha: None,
        instances: Vec::new(),
        level_ranges: Vec::new(),
        min_level: zmin,
        unresolved: 0,
        collision: Collision::default(),
        meta: Vec::new(),
        floor_pass: Vec::new(),
        depth_kind: Vec::new(),
        rooms: std::collections::HashMap::new(),
        clear: [20.0 / 255.0, 24.0 / 255.0, 20.0 / 255.0],
        state: Some(state),
        presentations: HashMap::new(),
        presentation_bands: PresentationBands::default(),
        stream_touched: HashSet::new(),
        interaction_dirty: HashSet::new(),
        blood: blood::Blood::default(),
        iso_regions: None,
        iso_region_files: BTreeMap::new(),
        pending_atlas_delta: AtlasDelta::default(),
        fbo_revision_clock: 0,
        fbo_revision_base: 0,
        fbo_chunk_revisions: HashMap::new(),
        gpu_atlas_patches: Vec::new(),
        gpu_atlas_full: false,
    };
    scene.rebuild();
    Ok(scene)
}

impl SceneState {
    /// The resident chunk at a world chunk position.
    pub fn chunk_at(&self, wx: i32, wy: i32) -> Option<&IsoChunk> {
        self.chunk_index.get(&(wx, wy)).map(|&i| &self.chunks[i])
    }

    /// zombie.iso.IsoGridSquare.setIsSeen(0, true) kept where `IsoGridSquare.save` reads it: bit 0 of the square's `vis` byte
    /// (`save`/`load` write and read `1 << playerIndex`). Resident and parked (recently streamed out) chunks both take it, so
    /// the memory survives the chunk leaving the window and coming back (the original reaches the same through the chunk
    /// save). Only squares that came from a save record (`SquareSave`) are marked: a generated square has no record to
    /// carry the byte. Returns how many squares changed. Does not touch the chunk's render revision or dirty set (the
    /// original does not mark a chunk modified for a seen bit either; the byte is written whenever the chunk is saved).
    pub fn remember_seen(&mut self, squares: &[(i32, i32, i32)]) -> usize {
        let mut changed = 0;
        for &(x, y, z) in squares {
            let (wx, wy) = (x.div_euclid(8), y.div_euclid(8));
            let chunk = match self.chunk_index.get(&(wx, wy)) {
                Some(&i) => Some(&mut self.chunks[i]),
                None => self
                    .stream
                    .as_mut()
                    .and_then(|s| s.parked.get_mut(&(wx, wy))),
            };
            let Some(sq) =
                chunk.and_then(|c| c.get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z))
            else {
                continue;
            };
            if let Some(save) = sq.save.as_mut() {
                if save.vis & 1 == 0 {
                    save.vis |= 1;
                    changed += 1;
                }
            }
        }
        changed
    }
}

/// The engine-side world a scene was built from, kept so that the scene can change (doors) and be rebuilt.
pub struct SceneState {
    pub world: IsoWorld,
    pub chunks: Vec<IsoChunk>,
    chunk_index: HashMap<(i32, i32), usize>,
    bounds: (i32, i32, i32, i32),
    levels: (i32, i32),
    missing: u64,
    /// Chunks read from the save's `map/*.bin` (the rest were created from the map).
    pub loaded_from_save: usize,
    /// Retained to keep chunk generation and neighbour-handshake state across loads.
    pub worldgen: Option<WorldGenRuntime>,
    /// Present only for bounded runtime chunk streaming.
    stream: Option<WorldStreamState>,
    fixed_save: Option<SaveFiles>,
    vehicle_obstruction: vehicle_obstruction::VehicleObstruction,
    /// The snow on the ground, of the live climate
    pub snow: snow::Snow,
    /// The wet ground and its puddles, of the session's climate
    pub puddles: zomboid_engine::zombie::iso::iso_puddles::PuddlesNow,
    /// Saved vehicles loaded from `<save_dir>/vehicles.db` within the loaded cell bounds.
    pub vehicles: Vec<(
        i32,
        zomboid_engine::zombie::vehicles::base_vehicle::BaseVehicle,
    )>,
}

/// Bounded resident chunks, backed by the same IsoWorld/WorldGen/RNG for the entire session.
/// Java's IsoChunkMap uses a rotating chunk grid; here the window is explicit because the
/// renderer owns a dynamic Vec rather than IsoChunkMap's two swap buffers.
struct WorldStreamState {
    root: std::path::PathBuf,
    save: Option<SaveFiles>,
    rand: RandAbstract<java::Random>,
    locked_houses: i32,
    /// The sandbox's BloodSplatLifespanDays
    blood_lifespan: i32,
    window: ChunkWindow,
    persist_worldgen: bool,
    zones: Vec<WorldGenZone>,
    // zombie.iso.IsoLot keeps a pooled file handle and reuses it for the next
    // chunk in the same lotpack. The Rust loader uses bytes, so preserve the
    // last pack across jobs rather than reading it once per requested chunk.
    lotpack_cache: Option<(std::path::PathBuf, Vec<u8>)>,
    texture_catalog: Option<TextureCatalog>,
    // Recently evicted *read-only/unsaved* chunks. An edited chunk is pinned until the
    // session ends; silently dropping the player's door changes would be incorrect.
    parked: HashMap<(i32, i32), IsoChunk>,
    parking_order: VecDeque<(i32, i32)>,
    dirty: HashSet<(i32, i32)>,
    // Fresh generated chunks cannot be persisted until their neighbour handshakes
    // finish. Keep them in memory if they leave a partially loaded window.
    pending_save: HashSet<(i32, i32)>,
    // `--persist-worldgen`: the chunks this session made.
    own_chunks: HashSet<(i32, i32)>,
    /// `--persist-worldgen`: the erosion of the chunks that come in
    erosion: Option<erosion::Erosion>,
    /// Changes of objects in chunks that are not here yet, by square and object: the session's Lua holds more chunks
    /// around the player than this window (the plants of a farm). Made when the chunk comes in.
    waiting_changes:
        HashMap<((i32, i32, i32), usize), zomboid_engine::zombie::lua::exposed_doors::WorldRequest>,
    // `--persist-worldgen`: the chunks of the save the port cannot read or write back whole
    // (`IsoChunk::writes_back`). They do not change and their files are never written.
    kept_files: HashSet<(i32, i32)>,
}

/// IsoChunk.update mutates the same blending and attachment flags that IsoChunk.Save
/// serializes. Do not discard a changed, disk-backed chunk as a clean cached copy.
#[derive(PartialEq, Eq)]
struct WorldGenSaveStamp {
    blending_done_full: bool,
    blending_done_partial: bool,
    blending_modified: [bool; 4],
    blending_depth: [i8; 4],
    attachments_done_full: bool,
    attachments_state: [bool; 5],
    attachments_partial: Option<Vec<(i32, i32, i32)>>,
}

impl From<&ChunkSave> for WorldGenSaveStamp {
    fn from(save: &ChunkSave) -> Self {
        Self {
            blending_done_full: save.blending_done_full,
            blending_done_partial: save.blending_done_partial,
            blending_modified: save.blending_modified,
            blending_depth: save.blending_depth,
            attachments_done_full: save.attachments_done_full,
            attachments_state: save.attachments_state,
            attachments_partial: save.attachments_partial.clone(),
        }
    }
}

/// The file of a chunk of the save; `None` where the save has none, and for one that cannot be read, which is then kept.
fn read_saved_chunk(
    path: &Path,
    key: (i32, i32),
    kept_files: &mut HashSet<(i32, i32)>,
) -> Option<Vec<u8>> {
    match vfs::read(path) {
        Ok(data) => Some(data),
        Err(e) => {
            if path.exists() {
                log::error!("{}: {e}; its file stays as it is", path.display());
                kept_files.insert(key);
            }
            None
        }
    }
}

fn saved_worldgen_stamps(chunks: &[IsoChunk]) -> HashMap<(i32, i32), WorldGenSaveStamp> {
    chunks
        .iter()
        .filter_map(|ch| {
            ch.save
                .as_deref()
                .map(|save| ((ch.wx, ch.wy), WorldGenSaveStamp::from(save)))
        })
        .collect()
}

fn changed_worldgen_stamps<'a>(
    chunks: &'a [IsoChunk],
    before: &'a HashMap<(i32, i32), WorldGenSaveStamp>,
) -> impl Iterator<Item = (i32, i32)> + 'a {
    chunks.iter().filter_map(move |ch| {
        let key = (ch.wx, ch.wy);
        let old = before.get(&key)?;
        let now = WorldGenSaveStamp::from(ch.save.as_deref()?);
        (*old != now).then_some(key)
    })
}

impl WorldStreamState {
    /// Puts sprites no chunk had yet into the atlas; `pending` keeps them for the drawing side. True when it grew.
    fn append_sprites(
        &mut self,
        atlas: &mut Atlas,
        pending: &mut AtlasDelta,
        missing: &HashSet<String>,
    ) -> Result<bool> {
        if missing.is_empty() {
            return Ok(false);
        }
        if self.texture_catalog.is_none() {
            self.texture_catalog = Some(
                TextureCatalog::open_with(&self.root, &loaded_mods::of(&self.root).pack_files())
                    .map_err(|e| anyhow!("texture catalog: {e}"))?,
            );
        }
        let delta = self
            .texture_catalog
            .as_mut()
            .expect("texture catalog initialized")
            .append_missing(atlas, missing)
            .map_err(|e| anyhow!("append texture atlas: {e}"))?;
        if delta.patches.is_empty() {
            return Ok(false);
        }
        pending.patches.extend(delta.patches);
        pending.sprites.extend(delta.sprites);
        pending.layers = delta.layers;
        pending.cursor = delta.cursor;
        Ok(true)
    }

    /// About four rows of the 19x19 window. The original keeps none: a chunk that leaves the map is saved and freed.
    const CLEAN_CACHE_LIMIT: usize = 81;

    fn park(&mut self, chunk: IsoChunk) {
        let key = (chunk.wx, chunk.wy);
        // Keep recently detached chunks, including clean disk-backed ones,
        // within the bounded cache: foreground interactions can still target
        // the previous published snapshot while the streamer is ahead.
        self.parking_order.retain(|old| *old != key);
        self.parked.insert(key, chunk);
        self.parking_order.push_back(key);
        // Bounded clean cache: changed chunks remain pinned to avoid losing unsaved edits.
        let mut attempts = 0;
        while self.parked.len()
            > Self::CLEAN_CACHE_LIMIT + self.dirty.len() + self.pending_save.len()
            && attempts < self.parking_order.len()
        {
            attempts += 1;
            let Some(old) = self.parking_order.pop_front() else {
                break;
            };
            if self.dirty.contains(&old) || self.pending_save.contains(&old) {
                self.parking_order.push_back(old);
            } else {
                self.parked.remove(&old);
            }
        }
    }
}

/// Stats for one completed resident-window update.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamReport {
    pub loaded: usize,
    pub unloaded: usize,
    pub restored_from_disk: usize,
    /// Chunks of the save the erosion was run on
    pub eroded: usize,
    pub teleported: bool,
    /// A different texture atlas was required; GPU bind groups must be replaced.
    pub atlas_changed: bool,
}

/// The render/collision work for one chunk. The Java IsoChunk.doLoadGridsquare
/// integrates squares individually; a newly completed chunk does not invalidate the
/// entire IsoChunkMap. Our contiguous wgpu vertex stream is assembled from these
/// per-chunk parts in (z, y, x) painter order, without recalculating existing squares.
/// One sprite of a chunk presentation level, as `present_chunk` stores it.
type PlacedSprite = (Instance, (i32, i32, i32, i32), bool, SpriteDepthKind);

#[derive(Clone, Default, PartialEq)]
pub struct ChunkPresentation {
    /// Per level, the sprites of the squares in (y, x) order.
    levels: BTreeMap<i32, Vec<PlacedSprite>>,
    collision: Collision,
    unresolved: u64,
    /// First occurrence of each atlas placement, computed once by the worker.
    depth_usage: std::sync::Arc<[FboDepthUsage]>,
}

impl ChunkPresentation {
    /// Read-only renderer preparation. Preserve the original presentation
    /// order; texture workers must not touch the live collision/world state.
    pub fn depth_instances(&self) -> impl Iterator<Item = (&Instance, SpriteDepthKind)> + '_ {
        self.levels
            .values()
            .flatten()
            .map(|(instance, _, _, kind)| (instance, *kind))
    }
}

type BandKey = (i32, i32); // (world z, chunk y)

/// Parallel vectors for a strip of eight world y rows at one level.
/// Chunks contribute in x order separately to each row, not block order.
#[derive(Default)]
struct PresentationBand {
    instances: Vec<Instance>,
    meta: Vec<(i32, i32, i32, i32)>,
    floor_pass: Vec<bool>,
    depth_kind: Vec<SpriteDepthKind>,
}

impl PresentationBand {
    fn with_room(sprites: usize) -> Self {
        Self {
            instances: Vec::with_capacity(sprites),
            meta: Vec::with_capacity(sprites),
            floor_pass: Vec::with_capacity(sprites),
            depth_kind: Vec::with_capacity(sprites),
        }
    }
    fn push(&mut self, &(sprite, location, floor, depth): &PlacedSprite) {
        self.instances.push(sprite);
        self.meta.push(location);
        self.floor_pass.push(floor);
        self.depth_kind.push(depth);
    }
    fn len(&self) -> usize {
        self.instances.len()
    }
}

#[derive(Default)]
struct PresentationBands {
    ordered: BTreeMap<BandKey, PresentationBand>,
    /// Offsets of the bands in the consumer's contiguous parallel vectors.
    offsets: BTreeMap<BandKey, std::ops::Range<usize>>,
    flat_levels: Option<(i32, i32)>,
}

impl PresentationBands {
    /// Refresh only chunk rows affected by the accepted snapshot. A chunk
    /// owns exactly eight successive y rows, and its BTreeMap is already
    /// ordered by (y,x); merge rows across chunks without sorting squares.
    fn refresh(
        &mut self,
        parts: &HashMap<(i32, i32), Arc<ChunkPresentation>>,
        touched: &HashSet<(i32, i32)>,
    ) -> HashSet<BandKey> {
        let mut dirty_rows: HashSet<i32> = touched.iter().map(|&(_, wy)| wy).collect();
        if self.flat_levels.is_none() {
            dirty_rows.extend(parts.keys().map(|&(_, wy)| wy));
            dirty_rows.extend(self.ordered.keys().map(|&(_, wy)| wy));
        }
        if dirty_rows.is_empty() {
            return HashSet::new();
        }
        let mut rows = BTreeMap::<i32, Vec<(i32, &ChunkPresentation)>>::new();
        for (&(wx, wy), part) in parts {
            if dirty_rows.contains(&wy) {
                rows.entry(wy).or_default().push((wx, part));
            }
        }
        let mut changed = HashSet::new();
        self.ordered.retain(|&(z, wy), _| {
            if dirty_rows.contains(&wy) {
                changed.insert((z, wy));
                false
            } else {
                true
            }
        });
        for (wy, mut chunks) in rows {
            chunks.sort_unstable_by_key(|&(wx, _)| wx);
            let mut levels = BTreeMap::<i32, Vec<_>>::new();
            for (_, part) in chunks {
                for (&z, sprites) in &part.levels {
                    levels.entry(z).or_default().push(&sprites[..]);
                }
            }
            for (z, mut chunks) in levels {
                let mut band = PresentationBand::with_room(chunks.iter().map(|c| c.len()).sum());
                let y0 = wy * 8;
                for y in y0..=y0 + 7 {
                    for rest in &mut chunks {
                        let (row, after) = rest.split_at(rest.partition_point(|s| s.1 .1 <= y));
                        row.iter().for_each(|sprite| band.push(sprite));
                        *rest = after;
                    }
                }
                if band.len() != 0 {
                    self.ordered.insert((z, wy), band);
                    changed.insert((z, wy));
                }
            }
        }
        changed
    }

    fn can_patch(&self, changed: &HashSet<BandKey>, levels: (i32, i32)) -> bool {
        self.flat_levels == Some(levels)
            && changed.iter().all(|key| {
                // Bands outside the current visible z range have no flat range.
                if key.0 < levels.0 || key.0 > levels.1 {
                    return true;
                }
                match (self.offsets.get(key), self.ordered.get(key)) {
                    (Some(range), Some(band)) => range.len() == band.len(),
                    (None, None) => true,
                    _ => false,
                }
            })
    }
}

fn room_index(state: &SceneState) -> HashMap<(i32, i32, i32), i32> {
    let (x0, y0, x1, y1) = state.bounds;
    let mut rooms = HashMap::new();
    for cy in y0..=y1 {
        for cx in x0..=x1 {
            let Some(cell) = state.world.meta_grid.get_cell_data(cx, cy) else {
                continue;
            };
            for r in &cell.room_list {
                let def = state.world.meta_grid.room(*r);
                for q in &def.rects {
                    for yy in q.y..q.y + q.h {
                        for xx in q.x..q.x + q.w {
                            rooms.insert((xx, yy, def.level), r.0 as i32);
                        }
                    }
                }
            }
        }
    }
    rooms
}

/// The chunks that the rooms of the meta-grid cells outside the cell bounds `old` reach or touch.
fn chunks_of_new_rooms(state: &SceneState, old: (i32, i32, i32, i32)) -> HashSet<(i32, i32)> {
    let (x0, y0, x1, y1) = state.bounds;
    let grid = &state.world.meta_grid;
    let mut chunks = HashSet::new();
    for (cx, cy) in (y0..=y1).flat_map(|cy| (x0..=x1).map(move |cx| (cx, cy))) {
        if (old.0..=old.2).contains(&cx) && (old.1..=old.3).contains(&cy) {
            continue;
        }
        let rooms = grid.get_cell_data(cx, cy).into_iter();
        for q in rooms
            .flat_map(|cell| &cell.room_list)
            .flat_map(|r| &grid.room(*r).rects)
        {
            for wy in (q.y - 1).div_euclid(8)..=(q.y + q.h).div_euclid(8) {
                chunks.extend(
                    ((q.x - 1).div_euclid(8)..=(q.x + q.w).div_euclid(8)).map(|wx| (wx, wy)),
                );
            }
        }
    }
    chunks
}

/// A square's matrix change found while presenting a chunk: x, y, z, matrix, path, vision.
type MatrixUpdate = (i32, i32, i32, i32, i32, i32);

/// A chunk and the 8 around it: what `SceneState` finds, without its lookup by position.
struct NearChunks<'a> {
    west: i32,
    north: i32,
    chunks: [Option<&'a IsoChunk>; 9],
}

impl<'a> NearChunks<'a> {
    fn new(state: &'a SceneState, wx: i32, wy: i32) -> Self {
        let (west, north) = (wx - 1, wy - 1);
        let chunks = std::array::from_fn(|i| {
            let key = (west + i as i32 % 3, north + i as i32 / 3);
            state.chunk_index.get(&key).map(|&at| &state.chunks[at])
        });
        NearChunks {
            west,
            north,
            chunks,
        }
    }
    fn chunk(&self, x: i32, y: i32) -> Option<&'a IsoChunk> {
        let (dx, dy) = (x.div_euclid(8) - self.west, y.div_euclid(8) - self.north);
        let inside = (0..3).contains(&dx) && (0..3).contains(&dy);
        self.chunks[inside.then_some((dx + dy * 3) as usize)?]
    }
}

impl GetSquare for NearChunks<'_> {
    fn chunk_min_level(&self, x: i32, y: i32) -> i32 {
        self.chunk(x, y).map_or(0, IsoChunk::get_min_level)
    }
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.chunk(x, y)?
            .get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

/// `collision`: `sprite_collision_flags` of the sprites met so far.
fn present_chunk(
    state: &SceneState,
    chunk: &IsoChunk,
    atlas: &Atlas,
    rooms: &HashMap<(i32, i32, i32), i32>,
    collision: &mut HashMap<SpriteRef, u16>,
) -> (ChunkPresentation, Vec<MatrixUpdate>) {
    let near = &NearChunks::new(state, chunk.wx, chunk.wy);
    let mut out = ChunkPresentation::default();
    let mut matrix_updates = Vec::new();
    let world = &state.world;
    let (aw, ah) = (atlas.width as f32, atlas.height as f32);
    let mut placements = HashSet::new();
    let mut depth_usage = Vec::new();
    for z in chunk.get_min_level()..=chunk.get_max_level() {
        for i in 0..64 {
            let Some(sq) = chunk.get_grid_square(i % 8, i / 8, z) else {
                continue;
            };
            let (matrix, path, vision) = sq.calculate_matrices(&world.alias, near);
            out.collision.set_collide_matrix(sq.x, sq.y, sq.z, matrix);
            matrix_updates.push((sq.x, sq.y, sq.z, matrix, path, vision));
            let mut mask = 0u16;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let other = near.get_grid_square(sq.x + dx, sq.y + dy, sq.z);
                    if (dx != 0 || dy != 0)
                        && sq
                            .test_collide_special_objects(&world.sprites, &world.alias, other, near)
                            .is_some()
                    {
                        mask |= 1 << ((dx + 1) + (dy + 1) * 3);
                    }
                }
            }
            out.collision.set_special_blocks(sq.x, sq.y, sq.z, mask);
            let (gx, gy) = (sq.x, sq.y);
            let p = iso(gx as f32, gy as f32, z);
            let (px, py) = (p[0] as i32, p[1] as i32);
            let room = rooms.get(&(gx, gy, z)).copied().unwrap_or(-1);
            let mut ordinal = 0;
            for object in &sq.objects {
                let floor = object_in_floor_pass(world, object);
                for (k, spr) in object
                    .sprite
                    .iter()
                    .chain(overlay_sprite(object).iter())
                    .chain(object.attached_anim_sprite.iter().flatten())
                    .enumerate()
                {
                    if k == 0 {
                        let flags = *(collision.entry(*spr))
                            .or_insert_with(|| sprite_collision_flags(world, *spr));
                        if flags != 0 {
                            out.collision.add(gx, gy, z, flags);
                        }
                    }
                    let Some(sprite) = world
                        .sprites
                        .sprite(*spr)
                        .name
                        .as_ref()
                        .and_then(|name| atlas.sprites.get(name))
                    else {
                        out.unresolved += 1;
                        continue;
                    };
                    let x = (px - sprite.orig_w / 2 + sprite.off_x) as f32;
                    let y = (py + TILE_H - sprite.orig_h + sprite.off_y) as f32
                        - object.render_y_offset * 2.0;
                    let kind = drawn_depth_kind(world, object, k, *spr);
                    let placement = (sprite.layer, sprite.ax, sprite.ay);
                    if placements.insert(placement) {
                        depth_usage.push(FboDepthUsage {
                            placement,
                            identity: FboSpriteIdentity {
                                square: (gx, gy, z),
                                ordinal,
                            },
                            kind,
                        });
                    }
                    ordinal += 1;
                    out.levels.entry(z).or_default().push((
                        Instance {
                            rect: [x, y, sprite.w as f32, sprite.h as f32],
                            uv: [
                                sprite.ax as f32 / aw,
                                sprite.ay as f32 / ah,
                                (sprite.ax as i32 + sprite.w) as f32 / aw,
                                (sprite.ay as i32 + sprite.h) as f32 / ah,
                            ],
                            layer: sprite.layer as f32,
                        },
                        (gx, gy, z, room),
                        floor,
                        kind,
                    ));
                }
            }
        }
    }
    out.levels.values_mut().for_each(Vec::shrink_to_fit);
    out.depth_usage = depth_usage.into();
    (out, matrix_updates)
}

/// Every sprite handle an object of a chunk holds.
fn object_sprites(
    obj: &zomboid_engine::zombie::iso::iso_object::IsoObject,
    sprite: &mut dyn FnMut(SpriteRef),
) {
    obj.sprite.into_iter().for_each(&mut *sprite);
    if let Some(a) = &obj.attached_anim_sprite {
        a.iter().copied().for_each(&mut *sprite);
    }
    match &obj.kind {
        ObjectKind::IsoDoor(d) => {
            d.open_sprite.into_iter().for_each(&mut *sprite);
            d.closed_sprite.into_iter().for_each(&mut *sprite);
        }
        ObjectKind::IsoThumpable(d) => {
            d.open_sprite.into_iter().for_each(&mut *sprite);
            d.closed_sprite.into_iter().for_each(&mut *sprite);
        }
        ObjectKind::IsoWindow(w) => {
            w.open_sprite.into_iter().for_each(&mut *sprite);
            w.closed_sprite.into_iter().for_each(&mut *sprite);
            w.smashed_sprite.into_iter().for_each(&mut *sprite);
            w.glass_removed_sprite.into_iter().for_each(&mut *sprite);
        }
        ObjectKind::IsoCurtain(c) => {
            c.open_sprite.into_iter().for_each(&mut *sprite);
            c.closed_sprite.into_iter().for_each(&mut *sprite);
        }
        _ => {}
    }
    if let Some(save) = &obj.save {
        save.overlay_sprite.into_iter().for_each(&mut *sprite);
        for splat in &save.wall_blood_splats {
            splat.sprite.into_iter().for_each(&mut *sprite);
        }
        if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Barbecue {
            normal,
            no_tank,
            ..
        } = &save.class
        {
            normal.iter().copied().for_each(&mut *sprite);
            no_tank.iter().copied().for_each(&mut *sprite);
        }
    }
}

/// Prepared off the World Streamer worker. Only changed chunks and their affected
/// neighbour presentations cross the channel. No full collision grid or full instance
/// vector is serialized with each completed job.
pub struct StreamSnapshot {
    pub report: StreamReport,
    pub chunks: Vec<IsoChunk>,
    pub removed: Vec<(i32, i32)>,
    /// The worker's sprites by name; None: an unnamed sprite (IsoWorldInventoryObject.load's `IsoSprite.CreateSprite`
    /// with no texture), made anew in the foreground manager
    pub sprite_names: Vec<(SpriteRef, Option<String>)>,
    pub atlas: Option<Atlas>,
    pub atlas_delta: Option<AtlasDelta>,
    pub presentations: Vec<((i32, i32), Arc<ChunkPresentation>)>,
    /// Grid-square vision matrices recalculated when neighbouring chunks change.
    /// These are part of the native IsoGridSquare state, not merely GPU data.
    /// Resident square coordinates and native collide/path/vision matrices.
    pub matrix_updates: Vec<MatrixUpdate>,
    pub min_level: i32,
    pub missing: u64,
    pub rooms: Option<HashMap<(i32, i32, i32), i32>>,
    /// The runtime rooms/buildings the worker made while loading chunks (IsoMetaGrid.getRoomByID creates them lazily). The
    /// squares of the chunks carry indices into these tables, so the foreground grid must hold the same ones.
    pub iso_tables: Option<IsoTables>,
    pub window: ChunkWindow,
    pub loaded_from_save: usize,
    /// Authoritative in-memory edits, including those to parked chunks.
    pub dirty_chunks: HashSet<(i32, i32)>,
    /// `--persist-worldgen`: the chunks this session made (`WorldStreamState::own_chunks`).
    own_chunks: HashSet<(i32, i32)>,
    kept_files: HashSet<(i32, i32)>,
    construction_flags: Vec<usize>,
}

/// The entries of one worker table that are new or changed since the snapshot before (index, value), ascending.
#[derive(Clone, Debug)]
struct TableChanges<T> {
    len: usize,
    entries: Vec<(usize, T)>,
}

impl<T: Clone + std::hash::Hash> TableChanges<T> {
    /// What of `now` differs from the hashes in `sent`, which become those of `now`.
    fn since(sent: &mut Vec<u64>, now: &[T]) -> Self {
        use std::hash::{DefaultHasher, Hasher};
        sent.truncate(now.len());
        let mut entries = Vec::new();
        for (i, value) in now.iter().enumerate() {
            let mut hasher = DefaultHasher::new();
            value.hash(&mut hasher);
            let hash = hasher.finish();
            match sent.get_mut(i) {
                Some(old) if *old == hash => continue,
                Some(old) => *old = hash,
                None => sent.push(hash),
            }
            entries.push((i, value.clone()));
        }
        Self {
            len: now.len(),
            entries,
        }
    }

    /// Makes `table` the worker's, keeping of an entry it replaces what `keep_live` says.
    fn apply(self, table: &mut Vec<T>, keep_live: impl Fn(&mut T, &T)) -> Result<()> {
        table.truncate(self.len);
        for (i, mut value) in self.entries {
            let len = table.len();
            match table.get_mut(i) {
                Some(live) => {
                    keep_live(&mut value, live);
                    *live = value;
                }
                None if i == len => table.push(value),
                None => return Err(anyhow!("worker room tables out of step at {i}")),
            }
        }
        Ok(())
    }
}

/// What the World Streamer sent so far of its room and building tables, as one hash per entry.
#[derive(Default)]
struct SentIsoTables {
    room_defs: Vec<u64>,
    building_defs: Vec<u64>,
    buildings: Vec<u64>,
    iso_rooms: Vec<u64>,
    iso_buildings: Vec<u64>,
}

/// The part of `IsoMetaGrid` that chunk loading grows: room/building defs and the runtime rooms and buildings. Only
/// what changed: the whole city's (tens of thousands of small blocks) went over for every new room, which left the
/// heap full of holes.
#[derive(Clone, Debug)]
pub struct IsoTables {
    room_defs: TableChanges<zomboid_engine::zombie::iso::room_def::RoomDef>,
    building_defs: TableChanges<zomboid_engine::zombie::iso::building_def::BuildingDef>,
    buildings: TableChanges<zomboid_engine::zombie::iso::iso_meta_grid::BuildingRef>,
    iso_rooms: TableChanges<zomboid_engine::zombie::iso::iso_meta_grid::IsoRoom>,
    iso_buildings: TableChanges<zomboid_engine::zombie::iso::iso_meta_grid::IsoBuilding>,
    /// The entries from an index on, the first one not sent before: these maps only grow.
    iso_room_by_id: (usize, Vec<(i64, usize)>),
    iso_building_by_id: (usize, Vec<(i64, usize)>),
}

impl IsoTables {
    fn since(
        sent: &mut SentIsoTables,
        g: &zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid,
    ) -> Self {
        let added = |map: &HashMap<i64, usize>, from: usize| {
            let new = map.iter().filter(|(_, i)| **i >= from);
            (from, new.map(|(id, i)| (*id, *i)).collect())
        };
        Self {
            iso_room_by_id: added(&g.iso_room_by_id, sent.iso_rooms.len()),
            iso_building_by_id: added(&g.iso_building_by_id, sent.iso_buildings.len()),
            room_defs: TableChanges::since(&mut sent.room_defs, &g.room_defs),
            building_defs: TableChanges::since(&mut sent.building_defs, &g.building_defs),
            buildings: TableChanges::since(&mut sent.buildings, &g.buildings),
            iso_rooms: TableChanges::since(&mut sent.iso_rooms, &g.iso_rooms),
            iso_buildings: TableChanges::since(&mut sent.iso_buildings, &g.iso_buildings),
        }
    }

    /// The worker's entries replace this grid's, but what play changed (rooms explored and spawned, lights, alarms,
    /// visits) happened here: the worker's copy never sees it.
    fn apply(self, g: &mut zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid) -> Result<()> {
        self.room_defs.apply(&mut g.room_defs, |new, live| {
            if new.meta_id == live.meta_id {
                new.explored |= live.explored;
                new.done_spawn |= live.done_spawn;
                new.lights_active = live.lights_active;
            }
        })?;
        self.building_defs
            .apply(&mut g.building_defs, |new, live| {
                if new.meta_id == live.meta_id {
                    new.alarmed &= live.alarmed;
                    new.seen |= live.seen;
                    new.has_been_visited |= live.has_been_visited;
                }
            })?;
        self.buildings.apply(&mut g.buildings, |_, _| {})?;
        self.iso_rooms.apply(&mut g.iso_rooms, |_, _| {})?;
        self.iso_buildings.apply(&mut g.iso_buildings, |_, _| {})?;
        for (map, (sent_before, added)) in [
            (&mut g.iso_room_by_id, self.iso_room_by_id),
            (&mut g.iso_building_by_id, self.iso_building_by_id),
        ] {
            // a room this grid made by itself gives way to the worker's
            map.retain(|_, i| *i < sent_before);
            map.extend(added);
        }
        Ok(())
    }
}

/// Keep a per-worker copy of last published objects. Unchanged chunks never
/// cross the completion channel; adjacent collision/vision data is refreshed
/// when a neighbour enters or leaves the window.
#[derive(Default)]
pub struct StreamSnapshotCache {
    previous: HashMap<(i32, i32), IsoChunk>,
    previous_bounds: Option<(i32, i32, i32, i32)>,
    previous_iso: Option<(usize, usize, usize)>,
    sent_iso: SentIsoTables,
}

impl Scene {
    /// Exact prospective depth order for the next FIFO publication, without
    /// accepting native chunk state or mutating the resident presentation.
    /// Used by source-page residency to pin the complete future working set,
    /// not all textures ever visited.
    pub fn prospective_depth_instances<'a>(
        &'a self,
        snapshot: &'a StreamSnapshot,
    ) -> Vec<(&'a Instance, SpriteDepthKind)> {
        let replaced: HashSet<_> = snapshot
            .presentations
            .iter()
            .map(|(key, _)| *key)
            .chain(snapshot.removed.iter().copied())
            .collect();
        let mut entries = Vec::with_capacity(self.instances.len());
        if snapshot.atlas.is_none() {
            for (i, &(x, y, z, _)) in self.meta.iter().enumerate() {
                if !replaced.contains(&(x.div_euclid(8), y.div_euclid(8))) {
                    entries.push(((z, y, x), &self.instances[i], self.depth_kind[i]));
                }
            }
        }
        for (_, part) in &snapshot.presentations {
            for (&z, sprites) in &part.levels {
                for (instance, (x, y, ..), _, kind) in sprites {
                    entries.push(((z, *y, *x), instance, *kind));
                }
            }
        }
        entries.sort_by_key(|(key, _, _)| *key);
        entries.into_iter().map(|(_, i, k)| (i, k)).collect()
    }

    pub fn prospective_sprite_depths(
        &self,
        snapshot: &StreamSnapshot,
    ) -> std::result::Result<Vec<(String, SpriteDepthKind)>, String> {
        let atlas = snapshot.atlas.as_ref().unwrap_or(&self.atlas);
        // the names of the placements `used` holds; the atlas has many times more
        let names = |used: &dyn Fn(&(u32, u32, u32)) -> bool| -> HashMap<_, &str> {
            let delta = snapshot.atlas_delta.iter().flat_map(|d| &d.sprites);
            (atlas.sprites.iter().chain(delta.map(|(name, s)| (name, s))))
                .map(|(name, s)| ((s.layer, s.ax, s.ay), name.as_str()))
                .filter(|(placement, _)| used(placement))
                .collect()
        };
        // A normal streaming scene already has one usage summary per chunk.
        // Merge the FIFO head's replacements with the retained summaries,
        // choosing the first global painter occurrence for every placement.
        // Fixed-region/filtered flat scenes use the old exact fallback.
        if snapshot.atlas.is_some()
            || (self.presentation_bands.flat_levels.is_some()
                && self.state.as_ref().is_some_and(|s| {
                    s.chunk_index
                        .keys()
                        .all(|key| self.presentations.contains_key(key))
                }))
        {
            let replaced: HashSet<_> = snapshot
                .presentations
                .iter()
                .map(|(key, _)| *key)
                .chain(snapshot.removed.iter().copied())
                .collect();
            let previous = self
                .presentations
                .iter()
                .filter(|(key, _)| snapshot.atlas.is_none() && !replaced.contains(*key))
                .map(|(_, part)| part);
            let next = snapshot.presentations.iter().map(|(_, part)| part);
            let mut first = HashMap::<_, FboDepthUsage>::new();
            for usage in previous
                .chain(next)
                .flat_map(|part| part.depth_usage.iter())
            {
                let entry = first.entry(usage.placement).or_insert(*usage);
                if usage.identity.painter_order() < entry.identity.painter_order() {
                    *entry = *usage;
                }
            }
            let names = names(&|placement| first.contains_key(placement));
            let mut usage: Vec<_> = first.into_values().collect();
            usage.sort_unstable_by_key(|u| u.identity.painter_order());
            return usage
                .into_iter()
                .map(|u| {
                    Ok((
                        names
                            .get(&u.placement)
                            .ok_or("unknown prospective sprite placement")?
                            .to_string(),
                        u.kind,
                    ))
                })
                .collect();
        }
        let names = names(&|_| true);
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for (instance, kind) in self.prospective_depth_instances(snapshot) {
            let key = (
                instance.layer.round() as u32,
                (instance.uv[0] * atlas.width as f32).round() as u32,
                (instance.uv[1] * atlas.height as f32).round() as u32,
            );
            if seen.insert(key) {
                result.push((
                    names
                        .get(&key)
                        .ok_or("unknown prospective sprite placement")?
                        .to_string(),
                    kind,
                ));
            }
        }
        Ok(result)
    }

    fn update_stream_presentations(
        &mut self,
        dirty: &HashSet<(i32, i32)>,
        refresh_rooms: bool,
    ) -> Vec<(i32, i32, i32, i32, i32, i32)> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        if refresh_rooms {
            self.rooms = room_index(state);
        }
        let mut rendered = Vec::new();
        let mut collision = HashMap::new();
        for key in dirty {
            let Some(&ci) = state.chunk_index.get(key) else {
                continue;
            };
            let (part, matrices) = present_chunk(
                state,
                &state.chunks[ci],
                &self.atlas,
                &self.rooms,
                &mut collision,
            );
            rendered.push((*key, part, matrices));
        }
        let Some(state) = self.state.as_mut() else {
            return Vec::new();
        };
        let mut updates = Vec::new();
        for (key, part, matrices) in rendered {
            for &(x, y, z, collide, path, vision) in &matrices {
                if state.set_matrices(x, y, z, (collide, path, vision)) {
                    updates.push((x, y, z, collide, path, vision));
                }
            }
            self.presentations.insert(key, Arc::new(part));
        }
        updates
    }

    /// Refresh dirty y bands in global painter order. Equal-sized bands are
    /// patched directly in the consumer vectors; a topology/length change
    /// only needs linear copies of the already ordered bands.
    fn compose_stream_instances(
        &mut self,
        touched: &HashSet<(i32, i32)>,
        object_changes: &HashSet<(i32, i32)>,
    ) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let restore_flat = self.presentation_bands.flat_levels.is_none();
        let (zmin, zmax) = state.levels;
        let changed = self
            .presentation_bands
            .refresh(&self.presentations, touched);
        if self.presentation_bands.can_patch(&changed, (zmin, zmax)) {
            for key in changed {
                if let (Some(range), Some(band)) = (
                    self.presentation_bands.offsets.get(&key),
                    self.presentation_bands.ordered.get(&key),
                ) {
                    self.instances[range.clone()].copy_from_slice(&band.instances);
                    self.meta[range.clone()].copy_from_slice(&band.meta);
                    self.floor_pass[range.clone()].copy_from_slice(&band.floor_pass);
                    self.depth_kind[range.clone()].copy_from_slice(&band.depth_kind);
                }
            }
        } else {
            // Preserve the public contiguous streams. No square sorting or
            // per-chunk traversal is necessary for unchanged bands.
            self.instances.clear();
            self.meta.clear();
            self.floor_pass.clear();
            self.depth_kind.clear();
            self.level_ranges.clear();
            self.presentation_bands.offsets.clear();
            for z in zmin..=zmax {
                self.level_ranges.push(self.instances.len() as u32);
                for (&key, band) in self
                    .presentation_bands
                    .ordered
                    .range((z, i32::MIN)..=(z, i32::MAX))
                {
                    let start = self.instances.len();
                    self.instances.extend_from_slice(&band.instances);
                    self.meta.extend_from_slice(&band.meta);
                    self.floor_pass.extend_from_slice(&band.floor_pass);
                    self.depth_kind.extend_from_slice(&band.depth_kind);
                    self.presentation_bands
                        .offsets
                        .insert(key, start..self.instances.len());
                }
            }
            self.level_ranges.push(self.instances.len() as u32);
            self.presentation_bands.flat_levels = Some((zmin, zmax));
        }
        self.min_level = zmin;
        self.unresolved = state.missing
            + self
                .presentations
                .values()
                .map(|part| part.unresolved)
                .sum::<u64>();
        if restore_flat {
            self.invalidate_all_fbo_chunks();
        } else {
            self.invalidate_fbo_chunks(touched, object_changes);
        }
    }

    /// IsoChunk.loadGridSquare: publish per-chunk presentation and object changes.
    /// Rebuild an unchanged chunk's collision only when the squares in its one-chunk
    /// neighbourhood have changed (the Java grid matrices consult nearby squares).
    pub fn stream_snapshot(
        &mut self,
        cache: &mut StreamSnapshotCache,
        report: StreamReport,
        include_atlas: bool,
    ) -> Result<StreamSnapshot> {
        let state = self
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("stream snapshot without state"))?;
        let stream = state
            .stream
            .as_ref()
            .ok_or_else(|| anyhow!("stream snapshot without window"))?;
        let window = stream.window;
        let initial = cache.previous_bounds.is_none();
        let keys: HashSet<_> = state
            .chunks
            .iter()
            .map(|chunk| (chunk.wx, chunk.wy))
            .collect();
        let candidates: HashSet<_> = if initial {
            keys.clone()
        } else {
            std::mem::take(&mut self.stream_touched)
        };
        let changed: HashSet<_> = state
            .chunks
            .iter()
            .filter(|ch| {
                candidates.contains(&(ch.wx, ch.wy))
                    && cache.previous.get(&(ch.wx, ch.wy)) != Some(*ch)
            })
            .map(|ch| (ch.wx, ch.wy))
            .collect();
        let removed: Vec<_> = cache
            .previous
            .keys()
            .filter(|key| !keys.contains(key))
            .copied()
            .collect();
        // Nearby squares can change their collision matrix even if their own
        // objects did not change, e.g. when a new chunk supplies an adjacent wall.
        let mut dirty = changed.clone();
        for &(wx, wy) in changed.iter().chain(removed.iter()) {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let neighbour = (wx + dx, wy + dy);
                    if keys.contains(&neighbour) {
                        dirty.insert(neighbour);
                    }
                }
            }
        }
        // A new meta-grid cell can introduce rooms extending into an old chunk.
        // Re-evaluate its room metadata on those rare window-boundary updates.
        let bounds_changed = cache.previous_bounds != Some(state.bounds);
        let mut before = HashMap::new();
        if initial || bounds_changed {
            if let (Some(old), false) = (cache.previous_bounds, initial) {
                let entered = chunks_of_new_rooms(state, old);
                let kept = keys.difference(&dirty).filter(|k| !entered.contains(k));
                before.extend(kept.filter_map(|k| Some((*k, self.presentations.get(k)?.clone()))));
            }
            dirty.extend(keys.iter().copied());
        }
        let matrix_updates = self.update_stream_presentations(&dirty, bounds_changed);
        // of those evaluated only for the new cell, the ones that came out the same are not published again
        for (key, old) in before {
            if self.presentations.get(&key) == Some(&old) {
                self.presentations.insert(key, old);
                dirty.remove(&key);
            }
        }
        for key in &removed {
            cache.previous.remove(key);
            self.presentations.remove(key);
        }
        let state = self
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("lost streaming state"))?;
        let mut chunk_changes = Vec::new();
        for chunk in &state.chunks {
            let key = (chunk.wx, chunk.wy);
            if changed.contains(&key) || candidates.contains(&key) {
                cache.previous.insert(key, chunk.clone());
            }
            if changed.contains(&key) {
                chunk_changes.push(chunk.clone());
            }
        }
        let mut refs = HashSet::new();
        for chunk in &chunk_changes {
            for z in chunk.get_min_level()..=chunk.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = chunk.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    for obj in &sq.objects {
                        refs.extend(double_door::counterpart_sprite(&state.world, obj));
                        object_sprites(obj, &mut |sprite| {
                            refs.insert(sprite);
                        });
                    }
                }
            }
        }
        let sprite_names: Vec<_> = refs
            .into_iter()
            .map(|spr| (spr, state.world.sprites.sprite(spr).name.clone()))
            .collect();
        let bounds = state.bounds;
        let rooms_changed = cache.previous_bounds != Some(bounds);
        let g = &state.world.meta_grid;
        let iso_now = (
            g.iso_rooms.len(),
            g.iso_buildings.len(),
            g.building_defs.len(),
        );
        let iso_tables =
            (cache.previous_iso != Some(iso_now)).then(|| IsoTables::since(&mut cache.sent_iso, g));
        cache.previous_iso = Some(iso_now);
        cache.previous_bounds = Some(bounds);
        let presentations = dirty
            .into_iter()
            .filter_map(|key| self.presentations.get(&key).map(|part| (key, part.clone())))
            .collect();
        // Stable UV coordinates mean an atlas extension only transfers the new
        // rectangles. The full RGBA array crosses the channel once at startup, and the worker does not read it again.
        let atlas = initial.then(|| {
            let rgba = std::mem::take(&mut self.atlas.rgba);
            Atlas {
                rgba,
                ..self.atlas.clone()
            }
        });
        let atlas_delta = if initial {
            self.pending_atlas_delta = AtlasDelta::default();
            None
        } else if include_atlas && !self.pending_atlas_delta.patches.is_empty() {
            Some(std::mem::take(&mut self.pending_atlas_delta))
        } else {
            None
        };
        Ok(StreamSnapshot {
            report,
            chunks: chunk_changes,
            removed,
            sprite_names,
            atlas,
            atlas_delta,
            presentations,
            matrix_updates,
            min_level: state.levels.0,
            missing: state.missing,
            rooms: rooms_changed.then(|| self.rooms.clone()),
            iso_tables,
            window,
            loaded_from_save: state.loaded_from_save,
            dirty_chunks: state
                .stream
                .as_ref()
                .map(|s| s.dirty.clone())
                .unwrap_or_default(),
            own_chunks: state
                .stream
                .as_ref()
                .map(|s| s.own_chunks.clone())
                .unwrap_or_default(),
            kept_files: state
                .stream
                .as_ref()
                .map(|s| s.kept_files.clone())
                .unwrap_or_default(),
            construction_flags: state
                .stream
                .as_ref()
                .and_then(|s| s.save.as_ref())
                .and_then(|s| s.construction_zones.as_ref().ok())
                .and_then(Option::as_ref)
                .map(|z| z.changed_offsets())
                .unwrap_or_default(),
        })
    }

    /// Accept WorldStreamer results without recalculating all resident squares.
    /// Sprite handles are translated by name because the two IsoWorld instances differ.
    pub fn accept_stream_snapshot(&mut self, mut snapshot: StreamSnapshot) -> Result<StreamReport> {
        let state = self
            .state
            .as_mut()
            .ok_or_else(|| anyhow!("stream update without scene state"))?;
        if !snapshot.construction_flags.is_empty() {
            let save = state
                .stream
                .as_mut()
                .and_then(|s| s.save.as_mut())
                .ok_or_else(|| anyhow!("worker zone changes without original save"))?;
            let zones = save
                .construction_zones
                .as_mut()
                .map_err(|e| anyhow!(e.clone()))?
                .as_mut()
                .ok_or_else(|| anyhow!("worker zone changes without original map_zone"))?;
            zones
                .merge_offsets(&snapshot.construction_flags)
                .map_err(|e| anyhow!(e))?;
        }
        if let Some(t) = snapshot.iso_tables.take() {
            t.apply(&mut state.world.meta_grid)?;
        }
        let mut sprite_map = HashMap::new();
        for (remote, name) in snapshot.sprite_names {
            let local = match name {
                Some(name) => state.world.sprites.get_sprite(&name),
                // zombie.iso.objects.IsoWorldInventoryObject.load: a sprite of its own, no name, no texture
                None => state.world.sprites.create_sprite(None),
            };
            sprite_map.insert(remote, local);
        }
        let translate = |value: &mut Option<SpriteRef>| -> Result<()> {
            if let Some(reference) = value {
                *reference = *sprite_map
                    .get(reference)
                    .ok_or_else(|| anyhow!("stream worker sprite {:?} has no name", reference))?;
            }
            Ok(())
        };
        for chunk in &mut snapshot.chunks {
            for z in chunk.get_min_level()..=chunk.get_max_level() {
                for i in 0..64 {
                    // a square whose sprites have the same handles here stays shared with the worker's
                    let other_handles = |square: &IsoGridSquare| {
                        let mut other = false;
                        for object in &square.objects {
                            object_sprites(object, &mut |s| {
                                other |= sprite_map.get(&s) != Some(&s)
                            });
                            // or a window whose sprites have not their flags here yet
                            if let (false, ObjectKind::IsoWindow(w)) = (other, &object.kind) {
                                let flag = if w.north {
                                    IsoFlagType::windowN
                                } else {
                                    IsoFlagType::windowW
                                };
                                let sprites = [
                                    w.closed_sprite,
                                    w.open_sprite,
                                    w.smashed_sprite,
                                    w.glass_removed_sprite,
                                ];
                                let sm = &state.world.sprites;
                                other = object.save.is_none()
                                    || sprites
                                        .into_iter()
                                        .flatten()
                                        .any(|s| !sm.sprite(s).properties.has(flag));
                            }
                        }
                        other
                    };
                    if !(chunk.get_grid_square(i % 8, i / 8, z)).is_some_and(other_handles) {
                        continue;
                    }
                    let Some(square) = chunk.get_grid_square_mut(i % 8, i / 8, z) else {
                        continue;
                    };
                    for object in &mut square.objects {
                        translate(&mut object.sprite)?;
                        if let Some(attachments) = object.attached_anim_sprite.as_mut() {
                            for spr in attachments {
                                let mut v = Some(*spr);
                                translate(&mut v)?;
                                if let Some(mapped) = v {
                                    *spr = mapped;
                                }
                            }
                        }
                        match &mut object.kind {
                            ObjectKind::IsoDoor(d) => {
                                translate(&mut d.open_sprite)?;
                                translate(&mut d.closed_sprite)?;
                            }
                            ObjectKind::IsoThumpable(d) => {
                                translate(&mut d.open_sprite)?;
                                translate(&mut d.closed_sprite)?;
                            }
                            ObjectKind::IsoWindow(w) => {
                                translate(&mut w.open_sprite)?;
                                translate(&mut w.closed_sprite)?;
                                translate(&mut w.smashed_sprite)?;
                                translate(&mut w.glass_removed_sprite)?;
                                // IsoWindow's constructor and its load change the shared sprites. The window came
                                // from the worker, so here neither may have run.
                                let sm = &mut state.world.sprites;
                                if let Some(closed) =
                                    w.closed_sprite.filter(|_| object.save.is_none())
                                {
                                    let p = &mut sm.sprite_mut(closed).properties;
                                    p.unset(IsoFlagType::cutN);
                                    p.unset(IsoFlagType::cutW);
                                }
                                let others =
                                    [w.smashed_sprite, w.open_sprite, w.glass_removed_sprite];
                                zomboid_engine::zombie::iso::chunk_save::window_sprites(
                                    sm,
                                    w.north,
                                    w.closed_sprite,
                                    others,
                                );
                            }
                            ObjectKind::IsoCurtain(c) => {
                                translate(&mut c.open_sprite)?;
                                translate(&mut c.closed_sprite)?;
                            }
                            _ => {}
                        }
                        if let Some(save) = object.save.as_mut() {
                            translate(&mut save.overlay_sprite)?;
                            for splat in &mut save.wall_blood_splats {
                                translate(&mut splat.sprite)?;
                            }
                            if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Barbecue {
                                normal,
                                no_tank,
                                ..
                            } = &mut save.class
                            {
                                translate(normal)?;
                                translate(no_tank)?;
                            }
                        }
                    }
                }
            }
        }
        let removed: HashSet<_> = snapshot.removed.into_iter().collect();
        let mut parked = Vec::with_capacity(removed.len());
        if !removed.is_empty() {
            let mut resident = Vec::with_capacity(state.chunks.len());
            for chunk in std::mem::take(&mut state.chunks) {
                if removed.contains(&(chunk.wx, chunk.wy)) {
                    parked.push(chunk);
                } else {
                    resident.push(chunk);
                }
            }
            state.chunks = resident;
        }
        // The foreground may need to resume synchronous streaming if the
        // worker fails. Keep evicted edited chunks instead of silently losing
        // their object state on that fallback path.
        if let Some(stream) = state.stream.as_mut() {
            // the worker wrote the others that left the map: they need not stay here
            let resident: HashSet<_> = state.chunks.iter().map(|c| (c.wx, c.wy)).collect();
            stream.dirty.retain(|key| resident.contains(key));
            stream.dirty.extend(snapshot.dirty_chunks.iter().copied());
            stream.own_chunks.extend(snapshot.own_chunks);
            stream.kept_files.extend(snapshot.kept_files);
            for chunk in parked {
                stream.park(chunk);
            }
        }
        let existing: HashMap<_, _> = state
            .chunks
            .iter()
            .enumerate()
            .map(|(i, ch)| ((ch.wx, ch.wy), i))
            .collect();
        let mut changed_keys: HashSet<_> =
            snapshot.chunks.iter().map(|ch| (ch.wx, ch.wy)).collect();
        for chunk in snapshot.chunks {
            if let Some(&index) = existing.get(&(chunk.wx, chunk.wy)) {
                let mut chunk = chunk;
                blood::keep(&mut state.chunks[index], &mut chunk);
                state.chunks[index] = chunk;
            } else {
                state.chunks.push(chunk);
            }
        }
        state.chunk_index = state
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        // The worker updated these squares while preparing per-chunk collision.
        // Native movement and LOS read the actual square matrices, not
        // renderer collision masks. Propagate all three, including unchanged
        // chunks whose neighbours were loaded, removed or edited.
        for (x, y, z, collide, path, vision) in snapshot.matrix_updates {
            state.set_matrices(x, y, z, (collide, path, vision));
        }
        if let Some(runtime) = state.worldgen.as_mut() {
            runtime
                .generator
                .chunk_states
                .retain(|key, _| state.chunk_index.contains_key(key));
            for chunk in &state.chunks {
                if changed_keys.contains(&(chunk.wx, chunk.wy)) {
                    runtime.register_saved_chunk(chunk);
                }
            }
        }
        state.bounds = snapshot.window.cells();
        state.levels = (
            state
                .chunks
                .iter()
                .map(IsoChunk::get_min_level)
                .min()
                .unwrap_or(0),
            state
                .chunks
                .iter()
                .map(IsoChunk::get_max_level)
                .max()
                .unwrap_or(0),
        );
        state.missing = snapshot.missing;
        state.loaded_from_save = snapshot.loaded_from_save;
        if let Some(stream) = state.stream.as_mut() {
            stream.window = snapshot.window;
        }
        let mut report = snapshot.report;
        let atlas_started = std::time::Instant::now();
        let old_layers = self.atlas.layers;
        let replaced_atlas = snapshot.atlas.is_some();
        report.atlas_changed = if let Some(atlas) = snapshot.atlas {
            let changed = self.atlas.width != atlas.width
                || self.atlas.height != atlas.height
                || self.atlas.layers != atlas.layers
                || self.atlas.sprites != atlas.sprites
                || self.atlas.rgba != atlas.rgba;
            if changed {
                self.atlas = atlas;
                if self.stream_alpha.is_some() {
                    self.stream_alpha = Some(StreamAlpha::default());
                }
                self.gpu_atlas_full = true;
                self.gpu_atlas_patches.clear();
            }
            changed
        } else if let Some(delta) = snapshot.atlas_delta {
            let has_patches = !delta.patches.is_empty();
            let changed_extent = match &mut self.stream_alpha {
                Some(alpha) => self.atlas.apply_gpu_delta(&delta, alpha),
                None => self.atlas.apply_delta(&delta),
            }
            .map_err(anyhow::Error::msg)?;
            if changed_extent {
                self.gpu_atlas_full = true;
            }
            self.gpu_atlas_patches.extend(delta.patches);
            has_patches
        } else {
            false
        };
        if report.atlas_changed {
            log::debug!(
                "Foreground atlas: {} -> {} layers in {:.2}ms",
                old_layers,
                self.atlas.layers,
                atlas_started.elapsed().as_secs_f64() * 1000.0
            );
        }
        if let Some(rooms) = snapshot.rooms {
            self.rooms = rooms;
        }
        changed_keys.extend(removed.iter().copied());
        let mut touched = removed;
        for (key, part) in snapshot.presentations {
            touched.insert(key);
            self.presentations.insert(key, part);
        }
        for key in &touched {
            if !state.chunk_index.contains_key(key) {
                self.presentations.remove(key);
            }
        }
        self.collision.erase_chunks(&touched);
        for key in &touched {
            if let Some(part) = self.presentations.get(key) {
                self.collision.extend_from(&part.collision);
            }
        }
        self.compose_stream_instances(&touched, &changed_keys);
        if replaced_atlas && report.atlas_changed {
            self.invalidate_all_fbo_chunks();
        }
        Ok(report)
    }
}

impl Scene {
    /// IsoChunkMap.update: move a bounded residency window around a character.
    /// Existing chunks keep their object state. New chunks follow LoadOrCreate/LoadBrandNew,
    /// are postprocessed with all resident neighbours, then published to the renderer.
    /// The previous scene remains owned and usable if loading returns an error.
    pub fn stream_around(&mut self, x: f32, y: f32) -> Result<Option<StreamReport>> {
        self.stream_around_budget(x, y, usize::MAX)
    }

    /// IsoChunkMap.updateInternal: publish at most `budget` newly prepared chunks per
    /// update, rather than processing an entire incoming edge in one frame. The resident
    /// set may be sparse until subsequent calls finish the requested window.
    pub fn stream_around_budget(
        &mut self,
        x: f32,
        y: f32,
        budget: usize,
    ) -> Result<Option<StreamReport>> {
        self.stream_around_budget_inner(x, y, budget, true, None, None)
    }

    /// WorldStreamer.DoChunkAlways prepares chunks; IsoChunkMap.updateInternal
    /// incorporates their per-square presentation later on the render thread.
    /// The worker must not rebuild the whole scene for every completed chunk.
    pub fn stream_around_budget_unrebuilt(
        &mut self,
        x: f32,
        y: f32,
        budget: usize,
    ) -> Result<Option<StreamReport>> {
        self.stream_around_budget_inner(x, y, budget, false, None, None)
    }

    /// WorldStreamer.ChunkComparator: use the player's previous position to
    /// sort pending jobs by distance from the projected position ten tiles ahead.
    pub fn stream_around_budget_projected(
        &mut self,
        x: f32,
        y: f32,
        last_x: f32,
        last_y: f32,
        budget: usize,
    ) -> Result<Option<StreamReport>> {
        self.stream_around_budget_inner(x, y, budget, false, Some((last_x, last_y)), None)
    }

    /// Prioritise a grid square that movement has found missing. The normal
    /// scheduling order remains WorldStreamer.ChunkComparator when no hint exists.
    pub fn stream_around_budget_projected_priority(
        &mut self,
        x: f32,
        y: f32,
        last_x: f32,
        last_y: f32,
        budget: usize,
        priority: Option<(i32, i32)>,
    ) -> Result<Option<StreamReport>> {
        self.stream_around_budget_inner(x, y, budget, false, Some((last_x, last_y)), priority)
    }

    fn stream_around_budget_inner(
        &mut self,
        x: f32,
        y: f32,
        budget: usize,
        rebuild: bool,
        last_position: Option<(f32, f32)>,
        priority: Option<(i32, i32)>,
    ) -> Result<Option<StreamReport>> {
        if self.stream_alpha.is_some() {
            return Err(anyhow!(
                "GPU-owned atlas cannot perform synchronous streaming"
            ));
        }
        if budget == 0 {
            return Ok(None);
        }
        let world_age = self.blood_age();
        let Some(mut state) = self.state.take() else {
            return Ok(None);
        };
        // Save the resident identities, including states belonging to the player, until
        // the entire update (I/O, WorldGen and texture atlas) has succeeded.
        let started = std::time::Instant::now();
        let old_window = state.stream.as_ref().map(|stream| stream.window);
        let old_keys: HashSet<_> = state.chunks.iter().map(|c| (c.wx, c.wy)).collect();
        let mut detached = Vec::new();
        let result = (|| -> Result<Option<StreamReport>> {
            let Some(stream) = state.stream.as_mut() else {
                return Ok(None);
            };
            let next =
                ChunkWindow::for_player(x, y, stream.window.radius).map_err(|e| anyhow!(e))?;
            let diff = stream.window.diff(next);
            // Include missing chunks of the current window as well. Once a window is
            // published, its remaining queued chunks are still loaded on later ticks.
            let missing = match last_position {
                Some(previous) => next.missing_resident_projected(&old_keys, (x, y), previous),
                None => next.missing_resident(&old_keys),
            };
            let mut missing = missing;
            if let Some(wanted) = priority {
                ChunkWindow::prioritize_missing(&mut missing, wanted);
            }
            // With a bounded batch, an unloaded destination must be scheduled
            // first: otherwise a projected/explicit priority can consume the
            // budget and the destination check below discards all additions.
            ChunkWindow::prioritize_missing(&mut missing, (next.cx, next.cy));
            let needed: Vec<_> = missing
                .into_iter()
                .filter(|(wx, wy)| state.world.meta_grid.is_valid_chunk(*wx, *wy))
                .collect();
            if next == stream.window && needed.is_empty() {
                return Ok(None);
            }
            let mut additions: Vec<IsoChunk> = Vec::new();
            let mut restored = 0;
            let mut generated = HashSet::new();
            {
                let made = stream.save.as_mut().and_then(|sv| sv.item_factory.take());
                let factory = stream.save.as_ref().map(|sv| match made {
                    Some(made) => InventoryItemFactory::from_tables(&sv.dictionary, made),
                    None => InventoryItemFactory::new(
                        &sv.dictionary,
                        &sv.scripts,
                        sv.recorded_media.clone(),
                        &sv.recorded_media_lua,
                    ),
                });
                let kept_files = &mut stream.kept_files;
                let mut ctx = LoadContext {
                    sprites: &mut state.world.sprites,
                    alias: &state.world.alias,
                    glass_removed_window_sprite_map: &state
                        .world
                        .tile_definitions
                        .glass_removed_window_sprite_map,
                    smashed_window_sprite_map: &state
                        .world
                        .tile_definitions
                        .smashed_window_sprite_map,
                    meta_grid: &mut state.world.meta_grid,
                    rand: &mut stream.rand,
                    locked_houses: stream.locked_houses,
                    missing_tiles: Vec::new(),
                    lotpack_cache: stream.lotpack_cache.take(),
                };
                for (wx, wy) in needed.iter().take(budget) {
                    // IsoChunkMap.LoadChunkForLater tests world bounds, not lotheader presence.
                    if !ctx.meta_grid.is_valid_chunk(*wx, *wy) {
                        continue;
                    }
                    if let Some(mut cached) = stream.parked.remove(&(*wx, *wy)) {
                        stream.parking_order.retain(|old| *old != (*wx, *wy));
                        cached.set_loaded();
                        cached.population_new = false;
                        if let Some(runtime) = state.worldgen.as_mut() {
                            runtime.register_saved_chunk(&cached);
                        }
                        additions.push(cached);
                        continue;
                    }
                    let from_save = stream.save.as_ref().zip(factory.as_ref()).and_then(|(sv, f)| {
                        let path = sv.dir.join("map").join(wx.to_string()).join(format!("{wy}.bin"));
                        let data = read_saved_chunk(&path, (*wx, *wy), kept_files)?;
                        let has_lot_header = ctx.meta_grid.get_header(wx.div_euclid(32), wy.div_euclid(32)).is_some();
                        let mut sctx = SaveLoadContext {
                            sprites: &mut *ctx.sprites,
                            alias: ctx.alias,
                            dictionary: &sv.dictionary,
                            items: f,
                            meta_grid: &mut *ctx.meta_grid,
                            rand: &mut *ctx.rand,
                            has_lot_header,
                        };
                        match IsoChunk::load_from_disk_or_buffer(&data, *wx, *wy, &mut sctx) {
                            Ok(c) => {
                                if stream.persist_worldgen {
                                    let sprites = &*sctx.sprites;
                                    if let Err(e) = c.writes_back(sprites, Some(&sv.dictionary)) {
                                        log::warn!("chunk {wx},{wy}: {e}; its file stays as it is");
                                        kept_files.insert((*wx, *wy));
                                    }
                                }
                                Some(c)
                            }
                            Err(e) => {
                                log::warn!("stream chunk {wx},{wy} corrupt: {e}; generating from lotpack, its file stays as it is");
                                kept_files.insert((*wx, *wy));
                                None
                            }
                        }
                    });
                    let mut chunk = if let Some(saved) = from_save {
                        restored += 1;
                        let mut saved = saved;
                        if let Some(hours) = world_age {
                            saved.age_blood(stream.blood_lifespan, hours);
                        }
                        if let Some(runtime) = state.worldgen.as_mut() {
                            runtime.register_saved_chunk(&saved);
                        }
                        saved
                    } else {
                        if !kept_files.contains(&(*wx, *wy)) {
                            generated.insert((*wx, *wy));
                        }
                        let mut errors = Vec::new();
                        let mut generated_chunk = match state.worldgen.as_mut() {
                            Some(runtime) => runtime
                                .load_brand_new(
                                    *wx,
                                    *wy,
                                    &mut ctx,
                                    WorldGenCell {
                                        world_x: 0,
                                        world_y: 0,
                                    },
                                    &mut stream.zones,
                                    &mut errors,
                                )
                                .map_err(|e| anyhow!("stream WorldGen {wx},{wy}: {e}"))?,
                            None => {
                                return Err(anyhow!(
                                    "streaming requires the native WorldGen runtime"
                                ))
                            }
                        };
                        errors.extend(
                            zomboid_engine::zombie::iso::new_map_binary_file::on_new_chunk_loaded(
                                &mut ctx,
                                &stream.root.join("media"),
                                &state.world.basement_placements,
                                &mut generated_chunk,
                            ),
                        );
                        for e in errors {
                            log::warn!("stream chunk {wx},{wy}: {e}");
                        }
                        if let Some(sv) = &stream.save {
                            sv.create_iso_entities(
                                &mut generated_chunk,
                                ctx.sprites,
                                ctx.alias,
                                ctx.rand,
                            );
                        }
                        generated_chunk.population_new = true;
                        #[cfg(not(target_arch = "wasm32"))]
                        if stream.persist_worldgen {
                            crate::new_chunk_loot::make_unexplored(
                                &mut generated_chunk,
                                ctx.sprites,
                                ctx.alias,
                            )?;
                        }
                        generated_chunk
                    };
                    // WorldStreamer.DoChunkAlways, as in `load_region_from_save_internal`
                    let rand = &mut *ctx.rand;
                    chunk.load_in_world_streamer_thread(
                        ctx.sprites,
                        ctx.meta_grid,
                        ctx.alias,
                        &mut |n| rand.next(n),
                    );
                    chunk.set_loaded();
                    additions.push(chunk);
                }
                state.missing += ctx.missing_tiles.len() as u64;
                stream.lotpack_cache = ctx.lotpack_cache.take();
                let made = factory.map(InventoryItemFactory::into_tables);
                if let Some(sv) = stream.save.as_mut() {
                    sv.item_factory = made;
                }
            }
            // A map boundary can have no available chunks. Keep the existing window and
            // its collision grid rather than leaving the player in an empty world.
            let player = (next.cx, next.cy);
            if !additions.iter().any(|c| (c.wx, c.wy) == player)
                && !state.chunks.iter().any(|c| (c.wx, c.wy) == player)
            {
                return Err(anyhow!(
                    "stream destination chunk {},{} is not loaded",
                    player.0,
                    player.1
                ));
            }
            let load_ms = started.elapsed().as_secs_f64() * 1000.0;
            let mut eroded = 0;
            if let Some(e) = stream.erosion.as_mut() {
                e.follow_session();
                let done = e.load_chunks(
                    &mut additions,
                    &mut state.chunks,
                    &stream.kept_files,
                    &mut state.world.sprites,
                    &state.world.alias,
                );
                for key in done.into_iter().filter(|k| !generated.contains(k)) {
                    stream.dirty.insert(key);
                    eroded += 1;
                }
            }
            let count = additions.len();
            let newly_loaded: HashSet<_> =
                additions.iter().map(|chunk| (chunk.wx, chunk.wy)).collect();
            state.chunks.append(&mut additions);
            // IsoChunkMap.LoadRight/Left/Up/Down releases the outgoing edge before
            // IsoChunk.update. Otherwise blending could observe a neighbour already
            // outside the active window and set a done flag too early.
            let mut resident = Vec::with_capacity(state.chunks.len());
            for ch in std::mem::take(&mut state.chunks) {
                if next.contains(ch.wx, ch.wy) {
                    resident.push(ch);
                } else {
                    detached.push(ch);
                }
            }
            state.chunks = resident;
            let removed = detached.len();
            if let Some(runtime) = state.worldgen.as_mut() {
                let before = if stream.save.is_some() {
                    saved_worldgen_stamps(&state.chunks)
                } else {
                    HashMap::new()
                };
                runtime
                    .postprocess_near(
                        &mut state.chunks,
                        &mut state.world.sprites,
                        &state.world.alias,
                        &newly_loaded,
                    )
                    .map_err(|e| anyhow!("stream postprocess: {e}"))?;
                if let Some(save) = &stream.save {
                    stream
                        .dirty
                        .extend(changed_worldgen_stamps(&state.chunks, &before).filter(
                            |(wx, wy)| {
                                save.dir
                                    .join("map")
                                    .join(wx.to_string())
                                    .join(format!("{wy}.bin"))
                                    .is_file()
                            },
                        ));
                }
            }
            let postprocess_ms = started.elapsed().as_secs_f64() * 1000.0 - load_ms;
            // Blending and attachments may change existing adjacent chunks.
            // Only these chunks need new render/collision state or a delta copy.
            let mut affected = newly_loaded.clone();
            for &(wx, wy) in &newly_loaded {
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        affected.insert((wx + dx, wy + dy));
                    }
                }
            }
            for chunk in &detached {
                affected.insert((chunk.wx, chunk.wy));
            }
            // IsoChunk.loadInWorldStreamerThread / IsoGridSquare.RecalcProperties:
            // load_brand_new and WorldGen postprocessing populate the object
            // lists, not the aggregate square flags used by CalculateCollide.
            // Refresh newly resident and potentially modified neighbouring
            // squares before either snapshot publication or synchronous rebuild.
            // The initial scene load already performs this same pass.
            for chunk in &mut state.chunks {
                if !affected.contains(&(chunk.wx, chunk.wy)) {
                    continue;
                }
                chunk.change_squares(|square| square.recalc_properties(&state.world.sprites));
            }
            self.stream_touched.extend(affected.iter().copied());
            if stream.persist_worldgen {
                stream.own_chunks.extend(generated.iter().copied());
                stream.pending_save.extend(generated);
                // The blending/attachment handshake of a neighbour that comes later changes a chunk: its file is written
                // once its eight neighbours are here. Not when the whole window is: a player who drives never has that,
                // and the crash on the road waits for the files (`VehicleHost::run_stories`).
                let present: HashSet<_> = state.chunks.iter().map(|ch| (ch.wx, ch.wy)).collect();
                let done = |&(wx, wy): &(i32, i32)| {
                    present.contains(&(wx, wy))
                        && (0..9).map(|i| (wx + i % 3 - 1, wy + i / 3 - 1)).all(|n| {
                            present.contains(&n) || !state.world.meta_grid.is_valid_chunk(n.0, n.1)
                        })
                };
                let done: HashSet<_> = stream.pending_save.iter().copied().filter(done).collect();
                if !done.is_empty() {
                    let sv = stream
                        .save
                        .as_ref()
                        .ok_or_else(|| anyhow!("missing stream save"))?;
                    let mut bytes = Vec::new();
                    for chunk in &state.chunks {
                        if done.contains(&(chunk.wx, chunk.wy)) {
                            bytes.push((
                                chunk.wx,
                                chunk.wy,
                                chunk
                                    .save_to_buffer(&state.world.sprites, Some(&sv.dictionary))
                                    .map_err(|e| {
                                        anyhow!("stream serialize {},{}: {e}", chunk.wx, chunk.wy)
                                    })?,
                            ));
                        }
                    }
                    for (wx, wy, data) in bytes {
                        IsoChunk::save_bytes_to_disk(&sv.dir, wx, wy, &data)
                            .map_err(|e| anyhow!("stream save {wx},{wy}: {e}"))?;
                        stream.pending_save.remove(&(wx, wy));
                        stream.dirty.remove(&(wx, wy));
                    }
                }
            }
            // The Java TexturePack system looks up individual sprites. Avoid
            // re-reading all packs and repacking every previous sprite whenever
            // one more chunk introduces a new overlay.
            let atlas_started = std::time::Instant::now();
            let mut missing_sprites: HashSet<String> = HashSet::new();
            for ch in &state.chunks {
                if !affected.contains(&(ch.wx, ch.wy)) {
                    continue;
                }
                for z in ch.get_min_level()..=ch.get_max_level() {
                    for i in 0..64 {
                        let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                            continue;
                        };
                        for o in &sq.objects {
                            for spr in o
                                .sprite
                                .iter()
                                .chain(overlay_sprite(o).iter())
                                .chain(o.attached_anim_sprite.iter().flatten())
                            {
                                if let Some(name) = state.world.sprites.sprite(*spr).name.as_ref() {
                                    if !self.atlas.sprites.contains_key(name) {
                                        missing_sprites.insert(name.clone());
                                    }
                                }
                            }
                            let alternatives = match &o.kind {
                                ObjectKind::IsoDoor(d) => {
                                    [d.open_sprite, d.closed_sprite, None, None]
                                }
                                ObjectKind::IsoThumpable(d) => {
                                    [d.open_sprite, d.closed_sprite, None, None]
                                }
                                ObjectKind::IsoWindow(w) => [
                                    w.open_sprite,
                                    w.closed_sprite,
                                    w.smashed_sprite,
                                    w.glass_removed_sprite,
                                ],
                                ObjectKind::IsoCurtain(c) => {
                                    [c.open_sprite, c.closed_sprite, None, None]
                                }
                                _ => [None; 4],
                            };
                            for spr in alternatives
                                .into_iter()
                                .flatten()
                                .chain(double_door::counterpart_sprite(&state.world, o))
                            {
                                if let Some(name) = state.world.sprites.sprite(spr).name.as_ref() {
                                    if !self.atlas.sprites.contains_key(name) {
                                        missing_sprites.insert(name.clone());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let atlas_changed = stream.append_sprites(
                &mut self.atlas,
                &mut self.pending_atlas_delta,
                &missing_sprites,
            )?;
            log::debug!("World Streamer phases: load {:.1}ms postprocess {:.1}ms atlas {:.1}ms total {:.1}ms new {}",
                load_ms, postprocess_ms, atlas_started.elapsed().as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0, count);
            for chunk in detached.drain(..) {
                if let Some(runtime) = state.worldgen.as_mut() {
                    runtime.generator.chunk_states.remove(&(chunk.wx, chunk.wy));
                }
                stream.park(chunk);
            }
            state.chunk_index = state
                .chunks
                .iter()
                .enumerate()
                .map(|(i, ch)| ((ch.wx, ch.wy), i))
                .collect();
            state.bounds = next.cells();
            state.levels = (
                state
                    .chunks
                    .iter()
                    .map(IsoChunk::get_min_level)
                    .min()
                    .unwrap_or(0),
                state
                    .chunks
                    .iter()
                    .map(IsoChunk::get_max_level)
                    .max()
                    .unwrap_or(0),
            );
            stream.window = next;
            state.loaded_from_save += restored;
            self.min_level = state.levels.0;
            Ok(Some(StreamReport {
                loaded: count,
                unloaded: removed,
                restored_from_disk: restored,
                eroded,
                teleported: diff.teleport,
                atlas_changed,
            }))
        })();
        if result.is_err() {
            // An invalid save or unavailable texture pack must never erase chunks that
            // were resident before the shift. Release only this attempt's additions.
            let mut original = Vec::new();
            for ch in std::mem::take(&mut state.chunks) {
                if old_keys.contains(&(ch.wx, ch.wy)) {
                    original.push(ch);
                } else {
                    if let Some(runtime) = state.worldgen.as_mut() {
                        runtime.generator.chunk_states.remove(&(ch.wx, ch.wy));
                    }
                    if let Some(stream) = state.stream.as_mut() {
                        stream.park(ch);
                    }
                }
            }
            original.append(&mut detached);
            state.chunks = original;
            state.chunk_index = state
                .chunks
                .iter()
                .enumerate()
                .map(|(i, ch)| ((ch.wx, ch.wy), i))
                .collect();
            if let Some(window) = old_window {
                state.bounds = window.cells();
                if let Some(stream) = state.stream.as_mut() {
                    stream.window = window;
                }
            }
            state.levels = (
                state
                    .chunks
                    .iter()
                    .map(IsoChunk::get_min_level)
                    .min()
                    .unwrap_or(0),
                state
                    .chunks
                    .iter()
                    .map(IsoChunk::get_max_level)
                    .max()
                    .unwrap_or(0),
            );
        }
        self.state = Some(state);
        if matches!(result, Ok(Some(_))) {
            self.make_waiting_changes();
        }
        if rebuild && result.as_ref().ok().is_some_and(Option::is_some) {
            self.rebuild();
            // The synchronous path already consumed these updates directly.
            // Only the worker needs to retain a pending delta snapshot.
            self.stream_touched.clear();
            self.pending_atlas_delta = AtlasDelta::default();
        }
        result
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Scene {
    /// Fills the containers of the chunks whose eight neighbours are loaded (`--persist-worldgen`): those this session
    /// made and those an earlier one left unfilled at the edge of its map (`isOverlayDone` of their squares).
    /// They then differ from their files: `save_changed_chunks` writes them. Returns how many chunks were done.
    pub fn fill_new_chunks(
        &mut self,
        loot: &mut crate::new_chunk_loot::NewChunkLoot,
        clock: &zomboid_engine::zombie::game_time::GameTime,
        player: (f32, f32),
    ) -> Result<usize> {
        use zomboid_engine::zombie::inventory::runtime::world::{ScriptLookups, Scripts};
        let Some(st) = self.state.as_mut() else {
            return Ok(0);
        };
        let Some(stream) = st.stream.as_mut().filter(|s| s.persist_worldgen) else {
            return Ok(0);
        };
        if stream.save.is_none() {
            return Ok(0);
        }
        let around = |(wx, wy): (i32, i32)| {
            (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (wx + dx, wy + dy)))
        };
        let mut ready: Vec<_> = st
            .chunks
            .iter()
            .map(|c| (c.wx, c.wy))
            .filter(|k| !loot.filled.contains(k) && !stream.kept_files.contains(k))
            .filter(|k| {
                around(*k).all(|n| {
                    st.chunk_index.contains_key(&n) || !st.world.meta_grid.is_valid_chunk(n.0, n.1)
                })
            })
            .collect();
        // a chunk of the save that is done is not looked at again
        ready.retain(|k| {
            let unfilled = stream.own_chunks.contains(k)
                || (st.chunk_index.get(k))
                    .is_some_and(|i| crate::new_chunk_loot::is_unfilled(&st.chunks[*i]));
            if !unfilled {
                loot.filled.insert(*k);
            }
            unfilled
        });
        if ready.is_empty() {
            return Ok(0);
        }
        ready.sort_unstable();
        // both read every item script: they are kept for the next chunk
        let Some(sv) = stream.save.as_mut() else {
            return Ok(0);
        };
        let (made, lookups) = (sv.item_factory.take(), sv.script_lookups.take());
        let factory = match made {
            Some(made) => InventoryItemFactory::from_tables(&sv.dictionary, made),
            None => InventoryItemFactory::new(
                &sv.dictionary,
                &sv.scripts,
                sv.recorded_media.clone(),
                &sv.recorded_media_lua,
            ),
        };
        let lookups = lookups.unwrap_or_else(|| ScriptLookups::new(&sv.scripts));
        let scripts = Scripts::from_lookups(&sv.scripts, lookups, &sv.dictionary);
        let batch = crate::new_chunk_loot::Batch {
            chunks: &mut st.chunks,
            sprites: &st.world.sprites,
            alias: &st.world.alias,
            meta_grid: &mut st.world.meta_grid,
            rand: &mut stream.rand,
            scripts: &scripts,
            factory: &factory,
            clock,
            player,
        };
        let filled = loot.fill(batch, &ready);
        let (made, lookups) = (factory.into_tables(), scripts.into_lookups());
        (sv.item_factory, sv.script_lookups) = (Some(made), Some(lookups));
        filled?;
        stream.dirty.extend(ready.iter().copied());
        self.stream_touched.extend(ready.iter().copied());
        Ok(ready.len())
    }
}

impl Scene {
    /// zombie.iso.IsoChunk.Save for what the player changed: with `--persist-worldgen`, writes every chunk that has
    /// changed since it was made, read or written, but those in `kept_files`. The game saves a chunk when it leaves the
    /// map and all of them when the world is left; `leaving` also writes the changed chunks whose neighbours never loaded
    /// (their blending flags are in the file, the next load goes on from them). As in ChunkSaveWorker.WriteQueuedSave, a
    /// chunk that fails does not stop the others; it stays changed. Returns how many were written.
    pub fn save_changed_chunks(&mut self, leaving: bool) -> Result<usize> {
        let Some(stream) = self.state.as_ref().and_then(|st| st.stream.as_ref()) else {
            return Ok(0);
        };
        let mut keys: Vec<_> = stream
            .dirty
            .iter()
            .filter(|k| !stream.kept_files.contains(k))
            .filter(|k| leaving || !stream.pending_save.contains(k))
            .copied()
            .collect();
        keys.sort_unstable();
        self.write_chunks(keys)
    }

    /// zombie.iso.IsoChunkMap.update's hot saves (ChunkSaveWorker.AddHotSave): the chunks where something was changed
    /// by hand (`requiresHotSave`) and that are not written yet, ten at most; the others wait for the next time.
    pub fn hot_save_chunks(&mut self) -> Result<usize> {
        let Some(stream) = self.state.as_ref().and_then(|st| st.stream.as_ref()) else {
            return Ok(0);
        };
        let mut keys: Vec<_> = (self.interaction_dirty.iter())
            .filter(|k| stream.dirty.contains(k) && !stream.kept_files.contains(k))
            .copied()
            .collect();
        keys.sort_unstable();
        keys.truncate(10);
        self.write_chunks(keys)
    }

    fn write_chunks(&mut self, keys: Vec<(i32, i32)>) -> Result<usize> {
        let Some(st) = self.state.as_mut() else {
            return Ok(0);
        };
        let Some(stream) = st.stream.as_mut().filter(|s| s.persist_worldgen) else {
            return Ok(0);
        };
        let Some(sv) = stream.save.as_ref() else {
            return Ok(0);
        };
        let mut written = 0;
        let mut failed = Vec::new();
        let regions = sv.dir.join("isoregiondata");
        self.iso_region_files.retain(|name, data| {
            let done = std::fs::create_dir_all(&regions)
                .and_then(|()| std::fs::write(regions.join(name), data));
            if let Err(e) = &done {
                failed.push(format!("{name}: {e}"));
            }
            done.is_err()
        });
        for (wx, wy) in keys {
            let resident = st.chunks.iter().find(|c| (c.wx, c.wy) == (wx, wy));
            let Some(chunk) = resident.or_else(|| stream.parked.get(&(wx, wy))) else {
                continue;
            };
            let done = chunk
                .save_to_buffer(&st.world.sprites, Some(&sv.dictionary))
                .and_then(|data| IsoChunk::rewrite_chunk(&sv.dir, wx, wy, &data));
            if let Err(e) = done {
                failed.push(format!("chunk {wx},{wy}: {e}"));
                continue;
            }
            stream.dirty.remove(&(wx, wy));
            stream.pending_save.remove(&(wx, wy));
            written += 1;
        }
        if !failed.is_empty() {
            return Err(anyhow!(
                "{written} changed chunks saved, not saved: {}",
                failed.join("; ")
            ));
        }
        Ok(written)
    }
}

impl SceneState {
    fn chunk(&self, x: i32, y: i32) -> Option<usize> {
        let (wx, wy) = (x.div_euclid(8), y.div_euclid(8));
        self.chunk_index.get(&(wx, wy)).copied()
    }
    fn square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        let i = self.chunk(x, y)?;
        self.chunks[i].get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
    }
    /// Collide, path and vision matrix of a square; false without the square. One that has them already is not copied.
    fn set_matrices(&mut self, x: i32, y: i32, z: i32, matrices: (i32, i32, i32)) -> bool {
        let square = self
            .chunk(x, y)
            .and_then(|i| self.chunks[i].get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z));
        let Some(square) = square else {
            return false;
        };
        if (
            square.collide_matrix,
            square.path_matrix,
            square.vision_matrix,
        ) != matrices
        {
            if let Some(square) = self.square_mut(x, y, z) {
                (
                    square.collide_matrix,
                    square.path_matrix,
                    square.vision_matrix,
                ) = matrices;
            }
        }
        true
    }
}
impl GetSquare for SceneState {
    fn chunk_min_level(&self, x: i32, y: i32) -> i32 {
        self.chunk(x, y)
            .map_or(0, |i| self.chunks[i].get_min_level())
    }
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        let i = self.chunk(x, y)?;
        self.chunks[i].get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

/// Position of a character with a continuous height, as the original keeps it (`IsoMovingObject.x/y/z`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// The resident surface chosen by IsoGameCharacter.getHeightAboveFloor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloorSurface {
    SolidFloor,
    Stairs,
    Slope,
    /// Original special case: the actual current square is at its chunk's
    /// minimum level, even when TreatAsSolidFloor is false.
    ChunkMinimum,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloorSample {
    pub square: (i32, i32, i32),
    pub floor_square: (i32, i32, i32),
    pub floor_z: f32,
    pub height_above_floor: f32,
    pub min_floor_z: i32,
    pub surface: FloorSurface,
}

/// Contact observed in the player's original separate() pass, before applying
/// its displacement. The controller owns bump state, RNG, and animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterContact {
    pub zombie_index: usize,
    pub position: Mover,
    pub heading: f32,
    /// Distance between the two proposed next positions, not current centres.
    pub distance: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharacterSeparation {
    pub delta: [f32; 2],
    pub contacts: Vec<CharacterContact>,
}

/// IsoMovingObject.width=.24, IsoZombie constructor/setWidth=.3.
const PLAYER_SEPARATION_WIDTH: f32 = 0.24;
const ZOMBIE_SEPARATION_WIDTH: f32 = 0.3;

/// Character branch of IsoMovingObject.separate, not CollisionManager's
/// polygon/weight solver (that branch is for non-character contacts).
fn character_separation_step(next: &mut [f32; 2], other: [f32; 2], width_sum: f32) -> Option<f32> {
    use zomboid_engine::zombie::iso::vector2::Vector2;
    let mut diff = Vector2::new(next[0] - other[0], next[1] - other[1]);
    let len = diff.get_length();
    if len >= width_sum {
        return None;
    }
    // Exact original zero-vector behavior: setLength normalizes zero to
    // zero; no arbitrary direction or teleport out of coincident centres.
    diff.set_length((len - width_sum) / 8.0);
    next[0] -= diff.x;
    next[1] -= diff.y;
    Some(len)
}

impl Scene {
    /// Scoped live player vs standing, non-attacking harness zombies.
    /// World::prepare_zombie_steps supplies their desired movements before
    /// this pass; their corrected proposals are consumed by World::step.
    /// The player's correction is passed to the existing static postupdate.
    ///
    /// Only resident current/adjacent squares are considered, in original
    /// navigation order N,NW,W,SW,S,SE,E,NE,current. No fake static blockers.
    /// No zombie-vs-zombie, attack, grapple, ragdoll or network simulation.
    pub fn separate_player_zombies(
        &self,
        player: Mover,
        delta: [f32; 2],
        zombies: &mut [crate::sim::Zombie],
        pushable: bool,
    ) -> std::result::Result<CharacterSeparation, String> {
        if ![player.x, player.y, player.z, delta[0], delta[1]]
            .into_iter()
            .all(f32::is_finite)
        {
            return Err("non-finite character separation input".into());
        }
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let p = (
            player.x.floor() as i32,
            player.y.floor() as i32,
            player.z.floor() as i32,
        );
        let ps = st
            .get_grid_square(p.0, p.1, p.2)
            .ok_or("player separation square not resident")?;
        let width = PLAYER_SEPARATION_WIDTH + ZOMBIE_SEPARATION_WIDTH;
        let mut next = [player.x + delta[0], player.y + delta[1]];
        // Prepare only admissible pairs before mutating proposals; an invalid
        // harness proposal cannot leave half of the contact pass applied.
        let mut pairs = Vec::new();
        for (index, z) in zombies.iter().enumerate() {
            if z.combat_dead || z.combat_prone || z.combat_reacting {
                continue;
            }
            if ![z.x, z.y, z.heading].into_iter().all(f32::is_finite) {
                return Err("non-finite harness zombie position".into());
            }
            if (player.z - z.z as f32).abs() > 0.3 {
                continue;
            }
            let c = (z.x.floor() as i32, z.y.floor() as i32, z.z);
            if c.2 != p.2 || c.0.abs_diff(p.0) > 1 || c.1.abs_diff(p.1) > 1 {
                continue;
            }
            let Some(zs) = st.get_grid_square(c.0, c.1, c.2) else {
                continue;
            };
            // The original checks isBlockedTo from each actor's own current
            // square. Keep the asymmetric stair-top predicate.
            let same = c == p;
            let forward = same || !ps.is_blocked_to(zs, st);
            let backward = same || !zs.is_blocked_to(ps, st);
            if !forward && !backward {
                continue;
            }
            // The existing isBlockedTo port lacks barricade-aware window/door
            // checks. Refuse this exceptional edge rather than invent contact.
            if !same
                && [ps, zs].into_iter().any(|sq| {
                    sq.objects
                        .iter()
                        .any(|o| matches!(o.kind, ObjectKind::IsoBarricade(_)))
                })
            {
                continue;
            }
            let Some(d) = z.pending_move else {
                return Err("harness zombie proposals must be prepared before separation".into());
            };
            if !d.into_iter().all(f32::is_finite) {
                return Err("non-finite harness zombie proposal".into());
            }
            let rank = if same {
                8
            } else {
                (0..8)
                    .find(|&i| {
                        let dir = IsoDirections::from_index(i);
                        dir.dx() == c.0 - p.0 && dir.dy() == c.1 - p.1
                    })
                    .unwrap_or(8)
            };
            pairs.push((rank, index, forward, backward, [z.x + d[0], z.y + d[1]]));
        }
        pairs.sort_by_key(|p| (p.0, p.1));
        let mut contacts = Vec::new();
        if pushable {
            for &(_, index, forward, _, zn) in &pairs {
                if !forward {
                    continue;
                }
                if let Some(distance) = character_separation_step(&mut next, zn, width) {
                    let z = &zombies[index];
                    contacts.push(CharacterContact {
                        zombie_index: index,
                        position: Mover {
                            x: z.x,
                            y: z.y,
                            z: z.z as f32,
                        },
                        heading: z.heading,
                        distance,
                    });
                }
            }
        }
        // Run the reciprocal character pass against the updated player next,
        // not a hard split of the first actor's correction. Original separation
        // is sequential and each actor moves only one eighth of penetration.
        for &(_, index, _, backward, mut zn) in &pairs {
            if backward
                && (!zombies[index].native_owned || zombies[index].native_pushable)
                && character_separation_step(&mut zn, next, width).is_some()
            {
                let z = &mut zombies[index];
                z.pending_move = Some([zn[0] - z.x, zn[1] - z.y]);
            }
        }
        // Preserve the supplied root-motion bits when there is no contact;
        // converting through absolute coordinates loses tiny movement.
        let delta = if contacts.is_empty() {
            delta
        } else {
            [next[0] - player.x, next[1] - player.y]
        };
        Ok(CharacterSeparation { delta, contacts })
    }
}

/// The two cardinally adjacent squares of a checked traversal. This is not
/// global noclip: the original state ignores only crossings within this span.
pub type TraversalSpan = ((i32, i32, i32), (i32, i32, i32));

/// An admitted horizontal rope transition, in the actual traversal direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // a Copy value type: a Box would lose Copy
pub enum RopeTransition {
    Window(WindowTarget),
    Fence(TraversalSpan),
}

/// Resident rope column and the admitted original finishClimbing exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RopeTarget {
    pub bottom: (i32, i32, i32),
    pub top: (i32, i32, i32),
    pub direction: IsoDirections,
    pub exit: RopeTransition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // a Copy value type: a Box would lose Copy
pub enum RopeEntry {
    Direct,
    Window(WindowTarget),
    Fence(TraversalSpan),
}

/// Resident window identity and expected state at the time of contextual selection.
/// Sprite IDs are original tile-definition IDs, independent of local SpriteRef allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowTarget {
    pub square: (i32, i32, i32),
    pub object_index: usize,
    pub span: TraversalSpan,
    pub open: bool,
    pub locked: bool,
    pub perma_locked: bool,
    /// IsoFlagType.exterior of the approach square, not the window owner.
    pub exterior: bool,
    pub smashed: bool,
    pub glass_removed: bool,
    pub health: i32,
    /// Glass on the square opposite the actor (the original smash landing side).
    pub floor_glass: Option<u8>,
    pub curtain: Option<WindowCurtainTarget>,
    pub barricade: Option<WindowBarricadeTarget>,
    pub opposite_barricade: Option<WindowBarricadeTarget>,
    pub north: bool,
    closed_sprite_id: i32,
    open_sprite_id: i32,
    smashed_sprite_id: Option<i32>,
    glass_removed_sprite_id: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowCurtainTarget {
    pub square: (i32, i32, i32),
    pub object_index: usize,
    pub open: bool,
    closed_sprite_id: i32,
    open_sprite_id: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBarricadeTarget {
    pub square: (i32, i32, i32),
    pub object_index: usize,
    pub plank_health: [i32; 4],
    pub metal_health: i32,
    pub metal_bar_health: i32,
}

/// Exact resident floor-glass pickup target. IDs are original tile IDs,
/// not process-local SpriteRefs; the object count guards index shifts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloorGlassTarget {
    pub square: (i32, i32, i32),
    pub object_index: usize,
    pub variant: u8,
    sprite_id: i32,
    object_count: usize,
}

impl WindowBarricadeTarget {
    pub fn is_wooden(&self) -> bool {
        self.metal_health <= 0 && self.metal_bar_health <= 0
    }
    pub fn num_planks(&self) -> usize {
        self.plank_health.iter().filter(|h| **h > 0).count()
    }
    pub fn last_plank_health(&self) -> Option<i32> {
        self.plank_health.iter().rev().copied().find(|h| *h > 0)
    }
}

impl WindowTarget {
    /// Acknowledgement of the precise requested action, after the FIFO
    /// authoritative snapshot has been accepted by the foreground scene.
    pub fn mutation_observed(
        self,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
        after: Self,
    ) -> bool {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        // Object indices of adjacent curtains can change when a barricade
        // is inserted/removed before them. The window's own index is stable.
        let mut expected = self;
        match mutation {
            M::Toggle { open } => {
                if self.open == open || self.perma_locked || self.smashed {
                    return false;
                }
                expected.open = open;
                expected.locked = false;
            }
            M::BreakLock => {
                if self.perma_locked || !self.locked || !self.exterior || self.open {
                    return false;
                }
                expected.perma_locked = true;
            }
            M::Smash { floor_glass } => {
                if self.smashed || self.open {
                    return false;
                }
                expected.smashed = true;
                expected.health = 0;
                if floor_glass.is_some() {
                    expected.floor_glass = floor_glass;
                }
            }
            M::RemoveGlass => {
                if !self.smashed || self.glass_removed {
                    return false;
                }
                expected.glass_removed = true;
            }
            M::ToggleCurtain => {
                let Some(mut c) = self.curtain else {
                    return false;
                };
                c.open = !c.open;
                expected.curtain = Some(c);
            }
            M::AddSheet => {
                if self.curtain.is_some()
                    || !after
                        .curtain
                        .is_some_and(|c| c.square == self.span.0 && c.open)
                {
                    return false;
                }
                expected.curtain = after.curtain;
            }
            M::RemoveSheet => {
                if self.curtain.is_none() {
                    return false;
                }
                expected.curtain = None;
            }
            M::Barricade { plank_health } => {
                let mut health = self.barricade.map_or([0; 4], |b| b.plank_health);
                let Some(slot) = health.iter_mut().find(|h| **h <= 0) else {
                    return false;
                };
                if plank_health <= 0 {
                    return false;
                }
                *slot = plank_health;
                let Some(b) = after.barricade else {
                    return false;
                };
                if b.square != self.span.0 || b.plank_health != health {
                    return false;
                }
                expected.barricade = Some(b);
            }
            M::MetalWorkReady => return false,
            M::Unbarricade => {
                let Some(mut b) = self.barricade else {
                    return false;
                };
                let Some(slot) = b.plank_health.iter_mut().rev().find(|h| **h > 0) else {
                    return false;
                };
                *slot = 0;
                expected.barricade = (b.num_planks() > 0).then_some(b);
            }
        }
        if let (Some(mut c), Some(observed)) = (expected.curtain, after.curtain) {
            c.object_index = observed.object_index;
            expected.curtain = Some(c);
        }
        expected == after
    }
}

fn window_runtime_sprite_names() -> impl Iterator<Item = String> {
    (0..4)
        .map(|i| format!("brokenglass_1_{i}"))
        .chain((16..24).map(|i| format!("fixtures_windows_curtains_01_{i}")))
        .chain((0..16).map(|i| format!("carpentry_01_{i}")))
        .chain((24..32).map(|i| format!("constructedobjects_01_{i}")))
}

fn curtain_type(
    dir: IsoDirections,
) -> zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType {
    use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
    match dir {
        IsoDirections::N => T::curtainN,
        IsoDirections::S => T::curtainS,
        IsoDirections::W => T::curtainW,
        IsoDirections::E => T::curtainE,
        _ => T::MAX,
    }
}

fn curtain_tile_index(dir: IsoDirections) -> i32 {
    match dir {
        IsoDirections::W => 16,
        IsoDirections::E => 17,
        IsoDirections::N => 18,
        IsoDirections::S => 19,
        _ => unreachable!(),
    }
}

fn plank_sprite_name(dir: IsoDirections, count: usize) -> String {
    let base = match dir {
        IsoDirections::W => 8,
        IsoDirections::N => 9,
        IsoDirections::E => 0,
        IsoDirections::S => 1,
        _ => unreachable!(),
    };
    format!("carpentry_01_{}", base + (count - 1) * 2)
}

/// World mutations emitted by the corresponding original action events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowObjectMutation {
    Toggle,
    BreakLock,
    RemoveGlass,
}

/// Resident ordinary door selected by the original contextual lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorOutcome {
    Toggle,
    Locked,
    Barricaded,
    Obstructed,
    UnknownObstruction,
    IncompleteGroup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoorTarget {
    pub square: (i32, i32, i32),
    pub object_index: usize,
    pub open: bool,
    pub north: bool,
    pub direction: IsoDirections,
    pub outcome: DoorOutcome,
    start: (i32, i32, i32),
    closed_sprite_id: i32,
    open_sprite_id: i32,
    locked: bool,
    locked_by_key: bool,
    key_id: i32,
    resolved_key_id: i32,
    matching_key: bool,
    next_locked: bool,
    next_locked_by_key: bool,
    /// the player's key opened the lock ("Unlock" is heard)
    unlocked_with_key: bool,
    thumpable: bool,
    garage: bool,
    double_door: bool,
    group_identity: u64,
    native_identity: u64,
}

impl DoorTarget {
    /// zombie.iso.objects.IsoDoor.ToggleDoorActual / IsoThumpable.ToggleDoorActual: the suffixes given to
    /// playDoorSound, in order (a door opened with the key plays "Open" twice, as the original).
    pub fn sounds(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.unlocked_with_key {
            out.push("Unlock");
            if !self.thumpable {
                out.push("Open");
            }
        }
        match self.outcome {
            DoorOutcome::Toggle => out.push(if self.open { "Close" } else { "Open" }),
            DoorOutcome::Locked => out.push("Locked"),
            DoorOutcome::Barricaded | DoorOutcome::Obstructed => out.push("Blocked"),
            DoorOutcome::UnknownObstruction | DoorOutcome::IncompleteGroup => {}
        }
        out
    }

    pub fn approach(self) -> (i32, i32, i32) {
        self.start
    }
}

/// zombie.iso.objects.IsoDoor.getSpriteEdge: contextual door precedence.
fn door_context_edge(
    st: &SceneState,
    o: &zomboid_engine::zombie::iso::iso_object::IsoObject,
    ignore_open: bool,
) -> Option<IsoDirections> {
    use IsoDirections as D;
    use IsoFlagType as F;
    let (open, north, thumpable) = match &o.kind {
        ObjectKind::IsoDoor(d) => (d.open, d.north, false),
        ObjectKind::IsoThumpable(d) if d.is_door => (d.open, d.north, true),
        _ => return None,
    };
    if open && !ignore_open {
        let p = o.sprite.map(|s| &st.world.sprites.sprite(s).properties);
        if !thumpable && p.is_some_and(|p| p.has_str(&st.world.alias, "GarageDoor")) {
            return Some(if north { D::N } else { D::W });
        }
        if p.is_some_and(|p| p.has(F::attachedE)) {
            return Some(D::E);
        }
        if p.is_some_and(|p| p.has(F::attachedS)) {
            return Some(D::S);
        }
        return Some(if north { D::W } else { D::N });
    }
    Some(if north { D::N } else { D::W })
}

#[derive(Clone, Copy)]
enum WindowContextEdge {
    None,
    Other,
    Window {
        square: (i32, i32, i32),
        index: usize,
    },
    Door {
        square: (i32, i32, i32),
        index: usize,
    },
}

/// zombie.characters.IsoPlayer.getContextDoorOrWindowOrWindowFrame and
/// zombie.iso.IsoGridSquare.getDoorOrWindowOrWindowFrame: open door first,
/// then reverse object order on the edge owner, then original-direction door fallback.
fn window_context_edge(
    st: &SceneState,
    start: (i32, i32, i32),
    dir: IsoDirections,
) -> WindowContextEdge {
    use IsoDirections as D;
    use WindowContextEdge as C;
    if !dir.is_cardinal() {
        return C::None;
    }
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    let Some(a) = st.get_grid_square(start.0, start.1, start.2) else {
        return C::None;
    };
    let Some(b) = st.get_grid_square(end.0, end.1, end.2) else {
        return C::None;
    };
    let open_door = |sq: &IsoGridSquare, d| {
        sq.objects.iter().position(|o| {
            o.special
                && (matches!(&o.kind, ObjectKind::IsoDoor(door) if door.open)
                    || matches!(&o.kind,ObjectKind::IsoThumpable(d) if d.is_door && d.open))
                && door_context_edge(st, o, false) == Some(d)
        })
    };
    if let Some(index) = open_door(a, dir) {
        return C::Door {
            square: start,
            index,
        };
    }
    let from_owner = matches!(dir, D::N | D::W);
    let owner = if from_owner { a } else { b };
    let north = matches!(dir, D::N | D::S);
    let edge = if north { D::N } else { D::W };
    let ignore_open = from_owner || a.is_blocked_to(b, st);
    for (index, o) in owner.objects.iter().enumerate().rev() {
        match &o.kind {
            ObjectKind::IsoWindow(w) if w.north == north => {
                return C::Window {
                    square: (owner.x, owner.y, owner.z),
                    index,
                }
            }
            ObjectKind::IsoWindowFrame { north: n } if *n == north => return C::Other,
            ObjectKind::IsoDoor(_) | ObjectKind::IsoThumpable(_)
                if door_context_edge(st, o, ignore_open) == Some(edge) =>
            {
                return C::Door {
                    square: (owner.x, owner.y, owner.z),
                    index,
                }
            }
            _ => {}
        }
    }
    if let Some(index) = owner.objects.iter().position(|o| {
        o.special
            && (matches!(&o.kind,ObjectKind::IsoDoor(d) if d.north == north)
                || matches!(&o.kind,ObjectKind::IsoThumpable(d) if d.is_door && d.north == north))
    }) {
        return C::Door {
            square: (owner.x, owner.y, owner.z),
            index,
        };
    }
    if from_owner && !a.is_blocked_to(b, st) {
        if let Some(index) = open_door(b, dir.rot180()) {
            return C::Door { square: end, index };
        }
    }
    C::None
}

/// Whether the chunks within `reach` tiles of a square can be changed: always in memory; with `--persist-worldgen` all but
/// those whose files are kept, which `Scene::save_changed_chunks` does not write.
fn can_change_chunks(st: &SceneState, square: (i32, i32, i32), reach: i32) -> bool {
    let Some(stream) = st.stream.as_ref().filter(|s| s.persist_worldgen) else {
        return true;
    };
    let chunks = |v: i32| (v - reach).div_euclid(8)..=(v + reach).div_euclid(8);
    chunks(square.0).all(|wx| chunks(square.1).all(|wy| !stream.kept_files.contains(&(wx, wy))))
}

/// zombie.iso.objects.IsoDoor.ToggleDoorActual/isDoorObstructed: ordinary
/// single-door interaction for a local player, with actual inventory keys.
fn checked_door(
    st: &SceneState,
    start: (i32, i32, i32),
    dir: IsoDirections,
    square: (i32, i32, i32),
    index: usize,
    keys: &[i32],
) -> std::result::Result<DoorTarget, String> {
    use IsoFlagType as F;
    let reject = |why: &str| format!("unsupported door {square:?} object {index}: {why}");
    if !can_change_chunks(st, square, 0) {
        return Err(reject("a chunk of the save that is not written back"));
    }
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    if !dir.is_cardinal() || (square != start && square != end) {
        return Err(reject("not adjacent"));
    }
    let owner = st
        .get_grid_square(square.0, square.1, square.2)
        .ok_or_else(|| reject("owner not resident"))?;
    let obj = owner
        .objects
        .get(index)
        .ok_or_else(|| reject("stale object index"))?;
    use zomboid_engine::zombie::iso::iso_object::IsoDoor;
    let converted;
    let (d, thumpable) = match &obj.kind {
        ObjectKind::IsoDoor(d) => (d, false),
        ObjectKind::IsoThumpable(t) if t.is_door => {
            converted = IsoDoor {
                open: t.open,
                north: t.north,
                locked: t.locked,
                locked_by_key: t.locked_by_key,
                key_id: t.key_id,
                closed_sprite: t.closed_sprite,
                open_sprite: t.open_sprite,
            };
            (&converted, true)
        }
        _ => return Err(reject("unsupported lock or door class")),
    };
    if !obj.special {
        return Err(reject("non-special door"));
    }
    let sm = &st.world.sprites;
    let displayed = obj.sprite.ok_or_else(|| reject("missing current sprite"))?;
    let double_door = sm
        .sprite(displayed)
        .properties
        .has_str(&st.world.alias, "DoubleDoor");
    let group = if double_door {
        Some(double_door::resolve_group(st, square, index)?)
    } else {
        None
    };
    let (closed, open) = if let Some(group) = &group {
        (group.selected.closed_sprite, group.selected.open_sprite)
    } else {
        let (Some(closed), Some(open)) = (d.closed_sprite, d.open_sprite) else {
            return Err(reject("missing sprite state"));
        };
        (closed, open)
    };
    let cs = sm.sprite(closed);
    let os = sm.sprite(open);
    if closed == open
        || cs.id == os.id
        || cs.name.is_none()
        || os.name.is_none()
        || displayed != if d.open { open } else { closed }
    {
        return Err(reject("invalid open/closed sprite pair"));
    }
    let garage = cs.properties.has_str(&st.world.alias, "GarageDoor");
    // Worker and presentation scenes may use different SpriteRef arena indices.
    // Identify every section by stable original sprite IDs and native state,
    // so a stale selection cannot silently toggle a changed neighbouring part.
    use std::hash::{Hash, Hasher};
    let dictionary = st
        .stream
        .as_ref()
        .and_then(|s| s.save.as_ref())
        .or(st.fixed_save.as_ref())
        .map(|s| &s.dictionary);
    let mut group_hash = std::collections::hash_map::DefaultHasher::new();
    let hash_part = |p: (i32, i32, i32),
                     i: usize,
                     h: &mut std::collections::hash_map::DefaultHasher|
     -> Result<(), String> {
        let o = st
            .get_grid_square(p.0, p.1, p.2)
            .and_then(|sq| sq.objects.get(i))
            .ok_or("group object disappeared")?;
        if o.save.is_some() {
            zomboid_engine::zombie::iso::chunk_save_writer::native_door_record(o, sm, dictionary)?
                .hash(h);
        }
        Ok(())
    };
    if let Some(group) = &group {
        group.north.hash(&mut group_hash);
        for p in &group.parts {
            (
                p.square,
                p.destination,
                p.destination_resident,
                p.object_index,
                p.index,
                sm.sprite(p.closed_sprite).id,
                sm.sprite(p.open_sprite).id,
                p.open,
                p.locked,
                p.locked_by_key,
                p.key_id,
                p.thumpable,
            )
                .hash(&mut group_hash);
            hash_part(p.square, p.object_index, &mut group_hash)?;
        }
    } else if garage {
        let group = garage::resolve_group(st, square, index)?;
        group.north.hash(&mut group_hash);
        for p in &group.parts {
            (
                p.square,
                p.object_index,
                p.index,
                sm.sprite(p.closed_sprite).id,
                sm.sprite(p.open_sprite).id,
                p.open,
                p.locked,
                p.locked_by_key,
                p.key_id,
            )
                .hash(&mut group_hash);
            hash_part(p.square, p.object_index, &mut group_hash)?;
        }
    }
    let group_identity = if double_door || garage {
        group_hash.finish()
    } else {
        0
    };
    // Low-level original helpers intentionally expose Java's partial updates.
    // Gameplay admission must not invoke them on incomplete resident groups:
    // a streamed-out inner leaf otherwise disappears when Java moves it.
    let incomplete_group = if let Some(g) = &group {
        g.parts.len() != 4
            || g.parts
                .iter()
                .any(|p| p.open != d.open || !p.destination_resident)
    } else if garage {
        let g = garage::resolve_group(st, square, index)?;
        g.parts.first().is_none_or(|p| p.index != 1)
            || g.parts.last().is_none_or(|p| p.index != 3)
            || g.parts.iter().any(|p| p.open != d.open)
    } else {
        false
    };
    let hoppable = !d.open
        && [F::HoppableN, F::HoppableW]
            .into_iter()
            .any(|f| cs.properties.has(f));
    if thumpable && garage {
        return Err(reject("unsupported constructed garage door"));
    }
    let opposite = if d.north {
        (square.0, square.1.wrapping_sub(1), square.2)
    } else {
        (square.0.wrapping_sub(1), square.1, square.2)
    };
    let actor = st
        .get_grid_square(start.0, start.1, start.2)
        .ok_or_else(|| reject("actor square not resident"))?;
    let other = st
        .get_grid_square(opposite.0, opposite.1, opposite.2)
        .ok_or_else(|| reject("opposite square not resident"))?;
    // IsoBarricade.GetBarricadeOnSquare checks the actual special object and
    // its direction, not the presence of unrelated furniture or doors.
    let barricaded = [
        (
            owner,
            if d.north {
                IsoDirections::N
            } else {
                IsoDirections::W
            },
        ),
        (
            other,
            if d.north {
                IsoDirections::S
            } else {
                IsoDirections::E
            },
        ),
    ]
    .into_iter()
    .any(|(sq, dir)| {
        sq.objects
            .iter()
            .any(|o| o.special && matches!(&o.kind,ObjectKind::IsoBarricade(b) if b.direction==dir))
    });
    // canBeOpenFromInside uses room identity and the actual exterior flag.
    // Force-locked doors do not receive this exemption.
    let force_locked = sm
        .sprite(obj.sprite.unwrap())
        .properties
        .has_str(&st.world.alias, "forceLocked");
    let unlock_from_inside = !actor.has(F::exterior)
        && !force_locked
        && (actor.room == owner.room || actor.room == other.room);
    // The original tests the door's own square, not standability of both
    // adjacent square centres. Vehicles are not yet live scene obstacles.
    let custom_lock = locks::custom_lock(obj);
    let building_key = |sq: &IsoGridSquare| {
        let grid = &st.world.meta_grid;
        let room = grid.iso_rooms.get(sq.room?)?;
        let building = grid.iso_buildings.get(room.building)?;
        Some(grid.building(building.def).key_id)
    };
    let mut resolved_key_id = d.key_id;
    let mut next_locked = d.locked;
    let mut next_locked_by_key = d.locked_by_key;
    let mut matching_key = false;
    let mut unlocked_with_key = false;
    // The original does not query obstructions until after the lock gates.
    let obstructed = || -> Result<bool, String> {
        if let Some(group) = &group {
            if double_door::static_obstructed(st, group) {
                Ok(true)
            } else {
                st.vehicle_obstruction.double(st, group)
            }
        } else if garage {
            st.vehicle_obstruction
                .garage(st, &garage::resolve_group(st, square, index)?)
        } else if owner.has(F::solid) || owner.has(F::solidtrans) || owner.has_tree {
            Ok(true)
        } else {
            st.vehicle_obstruction.ordinary(st, square)
        }
    };
    let obstruction_outcome = || match obstructed() {
        Ok(false) => None,
        Ok(true) => Some(DoorOutcome::Obstructed),
        Err(e) => {
            log::warn!("door obstruction unknown: {e}");
            Some(DoorOutcome::UnknownObstruction)
        }
    };
    // IsoDoor clears a hoppable gate's locks even before barricade admission.
    if hoppable && !thumpable {
        next_locked = false;
        next_locked_by_key = false;
    }

    // An incomplete resident group is a streaming/admission failure, not
    // an original obstruction event. Do not run even the unlock prefix.
    let outcome = if incomplete_group {
        next_locked = d.locked;
        next_locked_by_key = d.locked_by_key;
        DoorOutcome::IncompleteGroup
    } else if barricaded {
        DoorOutcome::Barricaded
    } else if thumpable {
        matching_key = resolved_key_id != -1 && keys.contains(&resolved_key_id);
        if next_locked_by_key && actor.has(F::exterior) && !matching_key {
            DoorOutcome::Locked
        } else {
            if next_locked_by_key && matching_key {
                unlocked_with_key = true;
                next_locked = false;
                next_locked_by_key = false;
            }
            if next_locked && actor.has(F::exterior) && !d.open {
                DoorOutcome::Locked
            } else if let Some(outcome) = obstruction_outcome() {
                outcome
            } else {
                next_locked = false;
                next_locked_by_key = false;
                DoorOutcome::Toggle
            }
        }
    } else {
        if resolved_key_id == -1 {
            resolved_key_id = match (building_key(owner), building_key(other)) {
                (Some(k), None) | (None, Some(k)) => k,
                (Some(k), Some(_)) if force_locked => k,
                _ => -1,
            };
        }
        if next_locked && resolved_key_id != -1 {
            next_locked_by_key = true;
        }
        if unlock_from_inside {
            next_locked = false;
            next_locked_by_key = false;
        }
        matching_key = resolved_key_id != -1 && keys.contains(&resolved_key_id);
        if !d.open && (next_locked_by_key || custom_lock) && !matching_key {
            DoorOutcome::Locked
        } else {
            if !d.open && (next_locked_by_key || custom_lock) && matching_key {
                unlocked_with_key = true;
                next_locked = false;
                next_locked_by_key = false;
            }
            let unlock = if garage {
                let interior = sm
                    .sprite(obj.sprite.unwrap())
                    .properties
                    .has_str(&st.world.alias, "InteriorSide");
                let owner_side = if d.north {
                    start.1 >= square.1
                } else {
                    start.0 >= square.0
                };
                interior == owner_side
            } else {
                matching_key
            };
            if !d.open && next_locked && !unlock {
                DoorOutcome::Locked
            } else if let Some(outcome) = obstruction_outcome() {
                outcome
            } else {
                next_locked = false;
                next_locked_by_key = false;
                DoorOutcome::Toggle
            }
        }
    };
    let mut identity = std::collections::hash_map::DefaultHasher::new();
    // Authored objects may not have native records yet; the existing exact
    // sprite/state identity remains part of the target even in that case.
    if obj.save.is_some() {
        zomboid_engine::zombie::iso::chunk_save_writer::native_door_record(obj, sm, dictionary)?
            .hash(&mut identity);
    }
    let native_identity = identity.finish();
    Ok(DoorTarget {
        square,
        object_index: index,
        open: d.open,
        north: d.north,
        direction: dir,
        start,
        closed_sprite_id: cs.id,
        open_sprite_id: os.id,
        outcome,
        locked: d.locked,
        locked_by_key: d.locked_by_key,
        key_id: d.key_id,
        resolved_key_id,
        matching_key,
        next_locked,
        next_locked_by_key,
        unlocked_with_key,
        thumpable,
        garage,
        double_door,
        group_identity,
        native_identity,
    })
}

/// The window at `objects[index]` of `square`, worked from `start`. What stands around it does not matter: only a climb
/// asks that (`window_passable`).
fn checked_window(
    st: &SceneState,
    start: (i32, i32, i32),
    dir: IsoDirections,
    square: (i32, i32, i32),
    index: usize,
) -> std::result::Result<WindowTarget, String> {
    if !can_change_chunks(st, square, 0) {
        return Err(format!(
            "unsupported window {square:?} object {index}: a chunk of the save that is not written back"
        ));
    }
    window_on_edge(st, start, dir, square, index)
}

/// zombie.iso.objects.IsoWindow.canClimbThroughHelper, the side reached: whether it has a floor. Without one the climb is
/// a fall. NOT PORTED: the vehicles around (`canStandAt`).
fn window_passable(st: &SceneState, t: WindowTarget) -> std::result::Result<bool, String> {
    let alias = &st.world.alias;
    let sq = st
        .get_grid_square(t.span.1 .0, t.span.1 .1, t.span.1 .2)
        .ok_or("window destination not resident")?;
    if sq.has(IsoFlagType::solid) || sq.has(IsoFlagType::water) {
        return Err("solid or water window destination".into());
    }
    if sheet_rope_endpoint(st, alias, t.span.1, false).is_some() {
        return Err("the sheet rope there is climbed by its own action".into());
    }
    let offset = if t.span.1 == t.square { 0.3 } else { 0.7 };
    let (dx, dy) = if t.north {
        (0.5, offset)
    } else {
        (offset, 0.5)
    };
    let floor = sq.treat_as_solid_floor(alias);
    let stairs_below = st
        .get_grid_square(sq.x, sq.y, sq.z - 1)
        .is_some_and(|b| b.has_stairs());
    if floor
        && !stairs_below
        && !zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            st,
            alias,
            sq.x as f32 + dx,
            sq.y as f32 + dy,
            sq.z as f32,
            19,
        )?
    {
        return Err("cannot stand at original landing point".into());
    }
    Ok(floor)
}

fn window_on_edge(
    st: &SceneState,
    start: (i32, i32, i32),
    dir: IsoDirections,
    square: (i32, i32, i32),
    index: usize,
) -> std::result::Result<WindowTarget, String> {
    use IsoDirections as D;
    use IsoFlagType as F;
    let reject = |why: &str| format!("unsupported window {square:?} object {index}: {why}");
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    let a = st
        .get_grid_square(start.0, start.1, start.2)
        .ok_or_else(|| reject("start not resident"))?;
    let b = st
        .get_grid_square(end.0, end.1, end.2)
        .ok_or_else(|| reject("destination not resident"))?;
    let owner = st
        .get_grid_square(square.0, square.1, square.2)
        .ok_or_else(|| reject("owner not resident"))?;
    let object = owner
        .objects
        .get(index)
        .ok_or_else(|| reject("stale object index"))?;
    let ObjectKind::IsoWindow(w) = &object.kind else {
        return Err(reject("not an IsoWindow"));
    };
    let north = matches!(dir, D::N | D::S);
    let expected_owner = if matches!(dir, D::N | D::W) {
        start
    } else {
        end
    };
    if !dir.is_cardinal() || square != expected_owner || w.north != north {
        return Err(reject("not the adjacent edge"));
    }
    if !object.special {
        return Err(reject("non-special window"));
    }
    if w.glass_removed && !w.smashed {
        return Err(reject("glass removed from intact window"));
    }
    let (Some(closed), Some(open)) = (w.closed_sprite, w.open_sprite) else {
        return Err(reject("missing sprite state"));
    };
    let sm = &st.world.sprites;
    let cs = sm.sprite(closed);
    let os = sm.sprite(open);
    // IsoWindow's map constructor defaults OpenTileOffset to zero. Fixed
    // windows (e.g. fixtures_windows_wood_24) intentionally use the closed
    // sprite for both states and have WindowLocked. ToggleWindow refuses
    // permaLocked, but smashing and clearing glass still use their own sprites.
    let fixed_glazing = closed == open
        && w.perma_locked
        && !w.open
        && cs.properties.has_str(&st.world.alias, "WindowLocked")
        && cs
            .properties
            .get(&st.world.alias, "OpenTileOffset")
            .is_none_or(|offset| zomboid_engine::java::parse_int(offset) == Some(0));
    if (!fixed_glazing && (closed == open || cs.id == os.id))
        || cs.name.is_none()
        || os.name.is_none()
    {
        return Err(reject("invalid open/closed sprite pair"));
    }
    let shown = if w.smashed {
        if w.glass_removed {
            w.glass_removed_sprite
        } else {
            w.smashed_sprite
        }
    } else {
        Some(if w.open { open } else { closed })
    };
    if shown.is_none() || object.sprite != shown {
        return Err(reject("invalid displayed window sprite"));
    }
    let flag = if north { F::windowN } else { F::windowW };
    if !cs.properties.has(flag)
        || !os.properties.has(flag)
        || !owner.has(flag)
        || shown.is_some_and(|s| !sm.sprite(s).properties.has(flag) || sm.sprite(s).name.is_none())
    {
        return Err(reject("missing window edge flags"));
    }
    let mut curtains = [None, None];
    let mut barricades = [None, None];
    let mut floor_glass = None;
    for (side, sq) in [a, b].into_iter().enumerate() {
        let face = if side == 0 { dir } else { dir.rot180() };
        let coords = (sq.x, sq.y, sq.z);
        for (oi, o) in sq.objects.iter().enumerate().filter(|(_, o)| o.special) {
            match &o.kind {
                // IsoGridSquare.getCurtain: the first one
                ObjectKind::IsoCurtain(c)
                    if curtains[side].is_none() && o.get_type(sm) == curtain_type(face) =>
                {
                    let (Some(closed), Some(open)) = (c.closed_sprite, c.open_sprite) else {
                        return Err(reject("missing curtain sprite pair"));
                    };
                    curtains[side] = Some(WindowCurtainTarget {
                        square: coords,
                        object_index: oi,
                        open: c.open,
                        closed_sprite_id: sm.sprite(closed).id,
                        open_sprite_id: sm.sprite(open).id,
                    });
                }
                // IsoBarricade.GetBarricadeOnSquare
                ObjectKind::IsoBarricade(b)
                    if barricades[side].is_none() && b.direction == face =>
                {
                    barricades[side] = Some(WindowBarricadeTarget {
                        square: coords,
                        object_index: oi,
                        plank_health: b.plank_health,
                        metal_health: b.metal_health,
                        metal_bar_health: b.metal_bar_health,
                    });
                }
                // IsoGridSquare.getBrokenGlass
                ObjectKind::IsoBrokenGlass if side == 1 && floor_glass.is_none() => {
                    let variant = o
                        .sprite
                        .and_then(|s| sm.sprite(s).name.as_deref())
                        .and_then(|s| s.strip_prefix("brokenglass_1_"))
                        .and_then(|s| s.parse::<u8>().ok())
                        .filter(|n| *n < 4)
                        .ok_or_else(|| reject("unknown floor glass sprite"))?;
                    floor_glass = Some(variant);
                }
                _ => {}
            }
        }
    }
    // HasCurtains prefers the geometrical opposite side, regardless of approach.
    let curtain = if square == start {
        curtains[1].or(curtains[0])
    } else {
        curtains[0].or(curtains[1])
    };
    Ok(WindowTarget {
        square,
        object_index: index,
        span: (start, end),
        open: w.open,
        locked: w.locked,
        perma_locked: w.perma_locked,
        exterior: a.has(F::exterior),
        smashed: w.smashed,
        glass_removed: w.glass_removed,
        north,
        health: w.health,
        floor_glass,
        curtain,
        barricade: barricades[0],
        opposite_barricade: barricades[1],
        closed_sprite_id: cs.id,
        open_sprite_id: os.id,
        smashed_sprite_id: w.smashed_sprite.map(|s| sm.sprite(s).id),
        glass_removed_sprite_id: w.glass_removed_sprite.map(|s| sm.sprite(s).id),
    })
}

// IsoPlayer.doContextHopOverFence: N/W edge owner is the current square;
// S/E is the destination. Admission is intentionally narrower than Java's
// complete contextual action system: only an ordinary, unambiguous low fence.
fn low_fence_geometry(
    grid: &impl GetSquare,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    start: (i32, i32, i32),
    dir: IsoDirections,
) -> std::result::Result<Option<TraversalSpan>, String> {
    low_fence_geometry_with_rope(grid, alias, sprites, start, dir, None)
}

fn low_fence_geometry_with_rope(
    grid: &impl GetSquare,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    start: (i32, i32, i32),
    dir: IsoDirections,
    rope_top: Option<(i32, i32, i32)>,
) -> std::result::Result<Option<TraversalSpan>, String> {
    use IsoDirections as D;
    use IsoFlagType as F;
    use IsoObjectType as T;
    if !dir.is_cardinal() {
        return Ok(None);
    }
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    let Some(a) = grid.get_grid_square(start.0, start.1, start.2) else {
        return Ok(None);
    };
    let Some(b) = grid.get_grid_square(end.0, end.1, end.2) else {
        return Ok(None);
    };
    let owner = if matches!(dir, D::N | D::W) { a } else { b };
    let north = matches!(dir, D::N | D::S);
    let (hop, other_hop, collide, other_collide, other_trans) = if north {
        (
            F::HoppableN,
            F::HoppableW,
            F::collideN,
            F::collideW,
            F::WallWTrans,
        )
    } else {
        (
            F::HoppableW,
            F::HoppableN,
            F::collideW,
            F::collideN,
            F::WallNTrans,
        )
    };
    let mut objects = owner.objects.iter().filter(|o| {
        o.sprite
            .is_some_and(|s| sprites.sprite(s).properties.has(hop))
    });
    let first = objects.next();
    if first.is_none() && !owner.has(hop) {
        return Ok(None);
    }
    let reject = |why: &str| {
        Err(format!(
            "unsupported low fence {start:?} {}: {why}",
            dir.name()
        ))
    };
    let Some(fence) = first else {
        return reject("square Hoppable flag without an edge object");
    };
    if objects.next().is_some() || !owner.has(hop) || !owner.has(collide) {
        return reject("multiple or overridden edge objects");
    }
    let Some(sprite) = fence.sprite else {
        return reject("missing fence sprite");
    };
    let sp = sprites.sprite(sprite);
    let p = &sp.properties;
    let forbidden = [
        F::TallHoppableN,
        F::TallHoppableW,
        F::CantClimb,
        F::climbSheetN,
        F::climbSheetS,
        F::climbSheetW,
        F::climbSheetE,
        F::climbSheetTopN,
        F::climbSheetTopS,
        F::climbSheetTopW,
        F::climbSheetTopE,
        F::windowN,
        F::windowW,
        F::WindowN,
        F::WindowW,
        F::doorN,
        F::doorW,
        F::DoorWallN,
        F::DoorWallW,
        F::WallN,
        F::WallW,
        F::WallNW,
        F::WallSE,
        F::solid,
        F::solidtrans,
        F::water,
    ];
    // IsoWorld.LoadTileDefinitions also stores several edge names as alias
    // properties, not flags. WallNTrans/WallWTrans alone are valid on a low
    // fence; opaque walls, door frames and unbreakable windows are not.
    let forbidden_props =
        |p: &zomboid_engine::zombie::core::properties::property_container::PropertyContainer| {
            [
                "WallN",
                "WallW",
                "WallNW",
                "WallNWTrans",
                "DoorWallN",
                "DoorWallW",
                "DoorWallNTrans",
                "DoorWallWTrans",
                "UnbreakableWindowN",
                "UnbreakableWindowW",
                "UnbreakableWindowNW",
            ]
            .into_iter()
            .any(|k| p.has_str(alias, k))
        };
    if !matches!(fence.kind, ObjectKind::IsoObject)
        || fence.special
        || fence.reroute_collide
        || fence
            .save
            .as_ref()
            .is_some_and(|s| s.sheet_rope_health.is_some() || s.moved_thumpable)
        || p.has(other_hop)
        || p.has(other_collide)
        || p.has(other_trans)
        || !p.has(collide)
        || forbidden.into_iter().any(|f| p.has(f))
        || forbidden_props(p)
        || !matches!(sp.tile_type, T::normal | T::wall | T::MAX)
    {
        return reject("not an ordinary single-direction low fence");
    }
    for sq in [a, b] {
        let rope_side = rope_top == Some((sq.x, sq.y, sq.z));
        let rope_anchor = rope_top.is_some() && !rope_side && sheet_rope_flags(sq).1;
        if (!rope_side && (!sq.has(F::solidfloor) || sq.get_floor(sprites).is_none()))
            || sq.has_stairs()
            || sq.get_sloped_surface_direction(alias).is_some()
            || [F::FloorHeightOneThird, F::FloorHeightTwoThirds, F::bed]
                .into_iter()
                .any(|f| sq.has(f))
            || forbidden
                .into_iter()
                .any(|f| sq.has(f) && !((rope_side || rope_anchor) && is_rope_flag(f)))
            || forbidden_props(&sq.properties)
        {
            return reject("non-clear floor, rope, tall fence, solid, wall, door or window");
        }
        // Check actual objects as well as the aggregate flags: open doors or
        // overridden properties may not retain their original collision flag.
        for object in &sq.objects {
            if std::ptr::eq(object, fence) {
                continue;
            }
            if matches!(
                object.kind,
                ObjectKind::IsoDoor(_)
                    | ObjectKind::IsoWindow(_)
                    | ObjectKind::IsoWindowFrame { .. }
                    | ObjectKind::IsoCurtain(_)
            ) || object.save.as_ref().is_some_and(|s| {
                s.moved_thumpable
                    || (s.sheet_rope_health.is_some()
                        && !((rope_side || rope_anchor)
                            && is_ordinary_rope_object(object, sprites)))
            }) {
                return reject("competing door, window, curtain or rope object");
            }
            if let Some(s) = object.sprite {
                let other = sprites.sprite(s);
                let props = &other.properties;
                if forbidden
                    .into_iter()
                    .any(|f| props.has(f) && !((rope_side || rope_anchor) && is_rope_flag(f)))
                    || forbidden_props(props)
                {
                    return reject("conflicting object properties");
                }
                // Low fences on a different edge may be separate candidates.
                // An ordinary wall is never the selected low fence.
                let low = props.has(F::HoppableN) != props.has(F::HoppableW);
                if (other.tile_type == T::wall
                    || props.has(F::collideN)
                    || props.has(F::collideW)
                    || props.has(F::WallNTrans)
                    || props.has(F::WallWTrans))
                    && !low
                {
                    return reject("separate wall/edge object");
                }
            }
        }
        // zombie.pathfind.LineClearCollideMain.canStandAtOld, flags 19
        // (ignore doors + close to walls, original fence landing query).
        if !rope_side
            && !zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
                grid,
                alias,
                sq.x as f32 + 0.5,
                sq.y as f32 + 0.5,
                sq.z as f32,
                19,
            )?
        {
            return reject("cannot stand at tile centre");
        }
    }
    Ok(Some((start, end)))
}

/// zombie.iso.objects.IsoWindow.isSheetRopeHere / isTopOfSheetRopeHere.
fn is_rope_flag(f: IsoFlagType) -> bool {
    use IsoFlagType as F;
    matches!(
        f,
        F::climbSheetN
            | F::climbSheetS
            | F::climbSheetW
            | F::climbSheetE
            | F::climbSheetTopN
            | F::climbSheetTopS
            | F::climbSheetTopW
            | F::climbSheetTopE
    )
}

fn is_ordinary_rope_object(
    o: &zomboid_engine::zombie::iso::iso_object::IsoObject,
    sm: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
) -> bool {
    use IsoFlagType as F;
    matches!(o.kind, ObjectKind::IsoObject)
        && !o.reroute_collide
        && o.sprite.is_some_and(|s| {
            let p = &sm.sprite(s).properties;
            [
                F::climbSheetN,
                F::climbSheetS,
                F::climbSheetW,
                F::climbSheetE,
                F::climbSheetTopN,
                F::climbSheetTopS,
                F::climbSheetTopW,
                F::climbSheetTopE,
            ]
            .into_iter()
            .any(|f| p.has(f))
        })
        && o.save.as_ref().is_none_or(|s| !s.moved_thumpable)
}

fn sheet_rope_flags(sq: &IsoGridSquare) -> (bool, bool) {
    use IsoFlagType as F;
    let top = [
        F::climbSheetTopN,
        F::climbSheetTopS,
        F::climbSheetTopW,
        F::climbSheetTopE,
    ]
    .into_iter()
    .any(|f| sq.has(f));
    let rope = top
        || [
            F::climbSheetN,
            F::climbSheetS,
            F::climbSheetW,
            F::climbSheetE,
        ]
        .into_iter()
        .any(|f| sq.has(f));
    (rope, top)
}

fn directional_rope_flags(dir: IsoDirections) -> Option<(IsoFlagType, IsoFlagType)> {
    use IsoDirections as D;
    use IsoFlagType as F;
    Some(match dir {
        D::N => (F::climbSheetN, F::climbSheetTopN),
        D::S => (F::climbSheetS, F::climbSheetTopS),
        D::W => (F::climbSheetW, F::climbSheetTopW),
        D::E => (F::climbSheetE, F::climbSheetTopE),
        _ => return None,
    })
}

/// ClimbSheetRopeState.setIdealDirection. Reject ambiguous multi-edge columns
/// in the ordinary slice, rather than aligning towards the wrong exit.
fn rope_direction(sq: &IsoGridSquare) -> Option<IsoDirections> {
    use IsoDirections as D;
    let mut dirs = [D::N, D::S, D::W, D::E].into_iter().filter(|&d| {
        directional_rope_flags(d).is_some_and(|(segment, top)| sq.has(segment) || sq.has(top))
    });
    let dir = dirs.next()?;
    dirs.next().is_none().then_some(dir)
}

fn rope_column_valid(
    st: &SceneState,
    bottom: (i32, i32, i32),
    top: (i32, i32, i32),
    dir: IsoDirections,
) -> bool {
    use IsoFlagType as F;
    if bottom.0 != top.0 || bottom.1 != top.1 || bottom.2 >= top.2 {
        return false;
    }
    let Some((segment, top_flag)) = directional_rope_flags(dir) else {
        return false;
    };
    for z in bottom.2..=top.2 {
        let Some(sq) = st.get_grid_square(bottom.0, bottom.1, z) else {
            return false;
        };
        if rope_direction(sq) != Some(dir)
            || sq.has(F::solid)
            || sq.has(F::solidtrans)
            || sq.has(F::water)
            || sq.has_stairs()
            || sq.get_sloped_surface_direction(&st.world.alias).is_some()
            || sq.has_tree
        {
            return false;
        }
        if z == bottom.2 {
            if !sq.has(F::solidfloor) || sq.get_floor(&st.world.sprites).is_none() {
                return false;
            }
        } else if sq.treat_as_solid_floor(&st.world.alias) {
            return false;
        }
        if z == top.2 {
            if !sq.has(top_flag) {
                return false;
            }
        } else if !sq.has(segment) || sheet_rope_flags(sq).1 {
            return false;
        }
    }
    true
}

fn rope_edge_transition(
    st: &SceneState,
    start: (i32, i32, i32),
    dir: IsoDirections,
    top: (i32, i32, i32),
) -> std::result::Result<Option<RopeTransition>, String> {
    use IsoFlagType as F;
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    if start != top && end != top {
        return Err("rope transition must touch admitted top".into());
    }
    let floor = if start == top { end } else { start };
    let Some(sq) = st.get_grid_square(floor.0, floor.1, floor.2) else {
        return Ok(None);
    };
    if !sq.has(F::solidfloor) || sq.get_floor(&st.world.sprites).is_none() {
        return Ok(None);
    }
    // addSheetRope may leave a matching top anchor on the floor side. No
    // unrelated rope flag is permitted there.
    if sheet_rope_flags(sq).0 {
        let toward_top = if start == top { dir.rot180() } else { dir };
        let Some((segment, anchor)) = directional_rope_flags(toward_top) else {
            return Ok(None);
        };
        if rope_direction(sq) != Some(toward_top) || sq.has(segment) || !sq.has(anchor) {
            return Ok(None);
        }
    }
    match window_context_edge(st, start, dir) {
        WindowContextEdge::Window { square, index } => {
            let w = window_on_edge(st, start, dir, square, index)?;
            // climbing in: canClimbThrough as for any window, and the rope's climb ends on that floor
            if start == top && (!window_passable(st, w)? || sq.has(F::solidtrans)) {
                return Ok(None);
            }
            if !w.open
                || w.smashed
                || w.glass_removed
                || w.barricade.is_some()
                || w.opposite_barricade.is_some()
                || w.curtain.is_some()
                || w.floor_glass.is_some()
            {
                return Ok(None);
            }
            Ok(Some(RopeTransition::Window(w)))
        }
        WindowContextEdge::None => {
            let span = low_fence_geometry_with_rope(
                st,
                &st.world.alias,
                &st.world.sprites,
                start,
                dir,
                Some(top),
            )?;
            if let Some(span) = span {
                // calculateClimbOutcome invokes canClimbThroughHelper on the
                // destination for ascent, using the current-square +.7 rule.
                if start == top {
                    let (dx, dy) = if dir.dy() != 0 {
                        (0.5, 0.7)
                    } else {
                        (0.7, 0.5)
                    };
                    if !zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
                        st,
                        &st.world.alias,
                        end.0 as f32 + dx,
                        end.1 as f32 + dy,
                        end.2 as f32,
                        19,
                    )? {
                        return Ok(None);
                    }
                }
                return Ok(Some(RopeTransition::Fence(span)));
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// zombie.characters.IsoGameCharacter.canClimbSheetRope / canClimbDownSheetRope:
/// walk the resident column in the original order; return the actual terminal square.
fn sheet_rope_endpoint(
    grid: &impl GetSquare,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    start: (i32, i32, i32),
    up: bool,
) -> Option<(i32, i32, i32)> {
    let (x, y, mut z) = start;
    while let Some(sq) = grid.get_grid_square(x, y, z) {
        let (rope, top) = sheet_rope_flags(sq);
        // IsoWindow.canClimbHere tests solid, then six stair types.
        if !rope || sq.has(IsoFlagType::solid) || sq.has_stairs() {
            return None;
        }
        if up {
            if z > start.2 && sq.treat_as_solid_floor(alias) {
                return None;
            }
            if top {
                return Some((x, y, z));
            }
        } else if sq.treat_as_solid_floor(alias) {
            return (z < start.2).then_some((x, y, z));
        }
        z = if up {
            z.checked_add(1)?
        } else {
            z.checked_sub(1)?
        };
    }
    None
}

/// zombie.characters.IsoPlayer.canClimbOverWall with isSafeToClimbOver and IsoWindow.canClimbThroughHelper: the wall, tall
/// fence or anything else with the wall flags on the edge from `start` towards `dir`. The caller has asked isSprinting.
fn tall_wall_geometry(
    grid: &impl GetSquare,
    alias: &zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    start: (i32, i32, i32),
    dir: IsoDirections,
) -> std::result::Result<Option<TraversalSpan>, String> {
    use IsoDirections as D;
    use IsoFlagType as F;
    use IsoObjectType as T;
    if !dir.is_cardinal() {
        return Ok(None);
    }
    let end = (
        start.0.wrapping_add(dir.dx()),
        start.1.wrapping_add(dir.dy()),
        start.2,
    );
    let Some(a) = grid.get_grid_square(start.0, start.1, start.2) else {
        return Ok(None);
    };
    let Some(b) = grid.get_grid_square(end.0, end.1, end.2) else {
        return Ok(None);
    };
    let stairs_below = (b.z.checked_sub(1))
        .and_then(|z| grid.get_grid_square(b.x, b.y, z))
        .is_some_and(|sq| sq.has_stairs());
    if b.has(F::water) || !b.treat_as_solid_floor(alias) && !stairs_below {
        return Ok(None);
    }
    if b.has(F::solid) || b.has(F::solidtrans) {
        return Ok(None);
    }
    let owner = if matches!(dir, D::N | D::W) { a } else { b };
    let north = matches!(dir, D::N | D::S);
    let (collide, hop) = if north {
        (F::collideN, F::HoppableN)
    } else {
        (F::collideW, F::HoppableW)
    };
    if owner.has(F::CantClimb) || !owner.has_type(T::wall) || !owner.has(collide) || owner.has(hop)
    {
        return Ok(None);
    }
    for sq in [a, b] {
        // getBuilding: the square's room
        if sq.have_roof || sq.room.is_some() || sq.room_id != -1 {
            return Ok(None);
        }
        let above =
            sq.z.checked_add(1)
                .and_then(|z| grid.get_grid_square(sq.x, sq.y, z));
        if let Some(above) = above {
            // Java's HasSlopedRoofNorth and HasSlopedRoofWest both test WestRoofB/M/T.
            if ([T::WestRoofB, T::WestRoofM, T::WestRoofT]
                .into_iter()
                .any(|t| above.has_type(t))
                && !above.has(F::isEave))
                || (std::ptr::eq(sq, owner) && above.has(collide))
            {
                return Ok(None);
            }
        }
    }
    // canClimbThroughHelper: IsoPlayer passes CURRENT as sq even for S/E, so it looks at the destination, +0.7 on the axis.
    // Its canClimbDownSheetRope is false over a floor, and without one there are stairs below here.
    let (dx, dy) = if north { (0.5, 0.7) } else { (0.7, 0.5) };
    if !stairs_below
        && !zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            grid,
            alias,
            b.x as f32 + dx,
            b.y as f32 + dy,
            b.z as f32,
            19,
        )?
    {
        return Ok(None);
    }
    Ok(Some((start, end)))
}

/// ClimbOverFenceState.isIgnoreCollide / ClimbOverWallState.isIgnoreCollide, inclusive bounds and same-level gate.
fn traversal_ignores_collision(
    span: TraversalSpan,
    from: (i32, i32, i32),
    to: (i32, i32, i32),
) -> bool {
    let (a, b) = span;
    if a.2 != b.2 || a.2 != from.2 || a.2 != to.2 {
        return false;
    }
    // The supported traversal may only suppress the one admitted cardinal
    // edge, even if a stale or malformed span reaches this collision layer.
    if a.0.abs_diff(b.0).saturating_add(a.1.abs_diff(b.1)) != 1 {
        return false;
    }
    let inside = |p: (i32, i32, i32)| {
        (a.0.min(b.0)..=a.0.max(b.0)).contains(&p.0) && (a.1.min(b.1)..=a.1.max(b.1)).contains(&p.1)
    };
    inside(from) && inside(to)
}

/// Extended spans are permitted only after re-resolving the original window
/// and every counter square; never turn a caller-provided rectangle into noclip.
fn counter_span_contains(span: TraversalSpan, from: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
    let (a, b) = span;
    let inside = |p: (i32, i32, i32)| {
        p.2 == a.2
            && (a.0.min(b.0)..=a.0.max(b.0)).contains(&p.0)
            && (a.1.min(b.1)..=a.1.max(b.1)).contains(&p.1)
    };
    a.2 == b.2
        && (a.0 == b.0 || a.1 == b.1)
        && inside(from)
        && inside(to)
        && from.0.abs_diff(to.0).saturating_add(from.1.abs_diff(to.1)) == 1
}

/// Resolved world facts for the supported dry, unencumbered locomotion slice.
/// Wet-ground, equipment, and bump events are supplied by their owning systems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerTerrain {
    pub in_room: bool,
    pub outside: bool,
    pub natural_floor: bool,
    pub sand: bool,
    pub tree_slow_factor: Option<f32>,
    /// IsoGameCharacter.isInTrees2(false), including bushes and hedges.
    pub in_trees: bool,
    /// IsoGameCharacter.isInTrees2(true), excludes small trees and bushes.
    pub in_trees_no_bush: bool,
}

/// Current/feeler square vegetation contacts from getGlobalMovementMod.
/// Rendering rustle and tree sounds are consumers of these world facts;
/// they do not change the numerical movement modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VegetationContact {
    pub current: Option<(i32, i32, i32)>,
    pub feeler: Option<(i32, i32, i32)>,
}

/// zombie.iso.IsoGridSquare.hasNaturalFloor / hasSand: use the actual floor sprite, not the atlas name.
fn player_floor_flags(name: &str) -> (bool, bool) {
    let natural =
        name.starts_with("blends_natural_01") || name.starts_with("floors_exterior_natural");
    let sand = (name.contains("blends_natural_01") || name.contains("floors_exterior_natural_01"))
        && (matches!(
            name,
            "blends_natural_01_0"
                | "blends_natural_01_5"
                | "blends_natural_01_6"
                | "blends_natural_01_7"
        ) || name.contains("floors_exterior_natural_24"));
    (natural, sand)
}

/// A window the context action reaches: its square (x, y, z), the facing direction, and the edge.
type WindowContextHit = ((i32, i32, i32), IsoDirections, WindowContextEdge);

impl Scene {
    /// zombie.characters.IsoPlayer.getContextDoorOrWindowOrWindowFrame:
    /// resolve the actual adjacent ordinary window, if selected on this edge.
    pub fn window_in_direction(
        &self,
        start: (i32, i32, i32),
        dir: IsoDirections,
    ) -> std::result::Result<Option<WindowTarget>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        match window_context_edge(st, start, dir) {
            WindowContextEdge::Window { square, index } => {
                checked_window(st, start, dir, square, index).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// zombie.characters.IsoPlayer.doContext: same-priority window actions
    /// retain the first front candidate, otherwise the first behind candidate.
    /// Unsupported competing actions prevent a window from replacing them.
    fn player_context_edge(
        &self,
        pos: Mover,
        dir: IsoDirections,
    ) -> std::result::Result<Option<WindowContextHit>, String> {
        use zomboid_engine::zombie::characters::player_context::context_direction_order;
        use IsoFlagType as F;
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if !pos.x.is_finite() || !pos.y.is_finite() || !pos.z.is_finite() || pos.z.fract() != 0.0 {
            return Ok(None);
        }
        let start = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32);
        let Some(current) = st.get_grid_square(start.0, start.1, start.2) else {
            return Ok(None);
        };
        let adjacent = |d: IsoDirections| {
            st.get_grid_square(
                start.0.wrapping_add(d.dx()),
                start.1.wrapping_add(d.dy()),
                start.2,
            )
        };
        let Some(order) = context_direction_order(pos.x, pos.y, dir, |d| adjacent(d).is_some())
        else {
            return Ok(None);
        };
        let mut competing = false;
        for (behind, dirs) in [(false, &order.front), (true, &order.behind)] {
            for d in dirs.iter().copied() {
                match window_context_edge(st, start, d) {
                    WindowContextEdge::Other => competing = true,
                    candidate @ (WindowContextEdge::Window { .. }
                    | WindowContextEdge::Door { .. }) => {
                        if competing {
                            return Err("unsupported contextual action precedes door/window".into());
                        }
                        return Ok(Some((start, d, candidate)));
                    }
                    WindowContextEdge::None if !behind => {
                        if let Some(next) = adjacent(d) {
                            let north = matches!(d, IsoDirections::N | IsoDirections::S);
                            let owner = if matches!(d, IsoDirections::N | IsoDirections::W) {
                                current
                            } else {
                                next
                            };
                            competing |= owner.has(if north { F::HoppableN } else { F::HoppableW })
                                || owner.has(if north {
                                    F::TallHoppableN
                                } else {
                                    F::TallHoppableW
                                });
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    pub fn player_window_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
    ) -> std::result::Result<Option<WindowTarget>, String> {
        let Some((start, d, WindowContextEdge::Window { square, index })) =
            self.player_context_edge(pos, dir)?
        else {
            return Ok(None);
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        checked_window(st, start, d, square, index).map(Some)
    }

    /// zombie.characters.IsoPlayer.doContextDoor: actual first contextual
    /// candidate, with no distance-based search.
    pub fn player_door_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
    ) -> std::result::Result<Option<DoorTarget>, String> {
        self.player_door_context_with_keys(pos, dir, &[])
    }

    pub fn player_door_context_with_keys(
        &self,
        pos: Mover,
        dir: IsoDirections,
        keys: &[i32],
    ) -> std::result::Result<Option<DoorTarget>, String> {
        let Some((start, d, WindowContextEdge::Door { square, index })) =
            self.player_context_edge(pos, dir)?
        else {
            return Ok(None);
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        checked_door(st, start, d, square, index, keys).map(Some)
    }

    /// zombie.characters.IsoPlayer.getContextDoorOrWindowOrWindowFrame.
    pub fn door_in_direction(
        &self,
        start: (i32, i32, i32),
        dir: IsoDirections,
    ) -> std::result::Result<Option<DoorTarget>, String> {
        self.door_in_direction_with_keys(start, dir, &[])
    }

    pub fn door_in_direction_with_keys(
        &self,
        start: (i32, i32, i32),
        dir: IsoDirections,
        keys: &[i32],
    ) -> std::result::Result<Option<DoorTarget>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        match window_context_edge(st, start, dir) {
            WindowContextEdge::Door { square, index } => {
                checked_door(st, start, dir, square, index, keys).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Original luautils.walkAdjWindowOrDoor uses an adjacent free tile;
    /// this bounded port only admits actual directional resident candidates.
    pub fn context_door_approaches(
        &self,
        square: (i32, i32, i32),
        index: usize,
        keys: &[i32],
    ) -> Vec<DoorTarget> {
        use IsoDirections as D;
        let mut out = Vec::new();
        for dir in [D::N, D::W, D::S, D::E] {
            for start in [square, (square.0 - dir.dx(), square.1 - dir.dy(), square.2)] {
                if let Ok(Some(t)) = self.door_in_direction_with_keys(start, dir, keys) {
                    if t.square == square && t.object_index == index && !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
        }
        out
    }
    pub fn revalidate_context_door(&self, t: DoorTarget, keys: &[i32]) -> Result<(), String> {
        if self.door_in_direction_with_keys(t.start, t.direction, keys)? != Some(t) {
            return Err("context door identity or state changed".into());
        }
        Ok(())
    }

    /// Observe the same window after a queued animation event, allowing its
    /// mutable state to change but rejecting a replaced or unsupported object.
    pub fn observe_window(
        &self,
        target: WindowTarget,
    ) -> std::result::Result<WindowTarget, String> {
        let (a, b) = target.span;
        let dir = match (b.0.checked_sub(a.0), b.1.checked_sub(a.1), a.2 == b.2) {
            (Some(0), Some(-1), true) => IsoDirections::N,
            (Some(0), Some(1), true) => IsoDirections::S,
            (Some(-1), Some(0), true) => IsoDirections::W,
            (Some(1), Some(0), true) => IsoDirections::E,
            _ => return Err("invalid window traversal span".into()),
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let current = checked_window(st, a, dir, target.square, target.object_index)?;
        if current
            != (WindowTarget {
                open: current.open,
                locked: current.locked,
                perma_locked: current.perma_locked,
                smashed: current.smashed,
                glass_removed: current.glass_removed,
                exterior: current.exterior,
                health: current.health,
                floor_glass: current.floor_glass,
                curtain: current.curtain,
                barricade: current.barricade,
                opposite_barricade: current.opposite_barricade,
                ..target
            })
        {
            return Err("stale window identity".into());
        }
        Ok(current)
    }

    fn revalidate_window(&self, target: WindowTarget) -> std::result::Result<(), String> {
        if self.observe_window(target)? != target {
            return Err("stale window state".into());
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoWindow.isInvincible: the sprite, or another object of its edge, protects the glass.
    fn window_invincible(&self, t: WindowTarget) -> bool {
        use IsoFlagType as F;
        let Some(st) = self.state.as_ref() else {
            return false;
        };
        let cut = if t.north { F::cutN } else { F::cutW };
        st.get_grid_square(t.square.0, t.square.1, t.square.2)
            .is_some_and(|sq| {
                sq.has(F::makeWindowInvincible)
                    && sq.objects.iter().enumerate().any(|(i, o)| {
                        o.sprite.is_some_and(|s| {
                            let p = &st.world.sprites.sprite(s).properties;
                            p.has(F::makeWindowInvincible) && (i == t.object_index || p.has(cut))
                        })
                    })
            })
    }

    /// zombie.iso.objects.IsoDoor.ToggleDoorActual: exact ordinary door mutation.
    pub fn toggle_door(&mut self, target: DoorTarget) -> std::result::Result<bool, String> {
        let changed = self.toggle_door_target_unrebuilt(target)?;
        if changed {
            self.rebuild();
        }
        Ok(changed)
    }

    /// Worker-side directional door mutation.
    pub fn toggle_door_target_unrebuilt(
        &mut self,
        target: DoorTarget,
    ) -> std::result::Result<bool, String> {
        let key = [target.resolved_key_id];
        let keys = if target.matching_key { &key[..] } else { &[] };
        if self.door_in_direction_with_keys(target.start, target.direction, keys)? != Some(target) {
            return Err("stale door identity or state".into());
        }
        self.apply_checked_door_toggle(target)
    }

    /// A door or curtain as a script left it (exposed_doors), whose rules ran in the menu session.
    pub fn set_object(
        &mut self,
        r: &zomboid_engine::zombie::lua::exposed_doors::WorldRequest,
    ) -> Result<(), String> {
        self.set_object_unrebuilt(r)?;
        self.rebuild();
        Ok(())
    }

    pub fn set_object_unrebuilt(
        &mut self,
        r: &zomboid_engine::zombie::lua::exposed_doors::WorldRequest,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
        if let R::AddFloorItem { at, .. } | R::RemoveFloorItem { at, .. } = r {
            return self.change_floor_item(*at, r);
        }
        if let R::AddObject { at, .. } | R::SetObject { at, .. } | R::RemoveObject { at, .. } = r {
            return self.change_built_object(*at, r);
        }
        if let R::Blood { spills, world_age } = r {
            self.spill_blood(spills, *world_age);
            return Ok(());
        }
        if let R::RemoveBlood { at, only_wall } = r {
            return self.remove_blood(*at, *only_wall);
        }
        if let R::HaveConstruction { at } = r {
            let st = self.state.as_mut().ok_or("player world unavailable")?;
            let save = st.stream.as_mut().and_then(|s| s.save.as_mut());
            if let Some(save) = save.or(st.fixed_save.as_mut()) {
                if let Some(zones) = save.construction_zones.as_mut().map_err(|e| e.clone())? {
                    zones.mark(&st.world.meta_grid, *at)?;
                }
            }
            return Ok(());
        }
        if let R::DisableErosion { at } = r {
            let st = self.state.as_mut().ok_or("player world unavailable")?;
            if let Some(c) = st.chunk(at.0, at.1) {
                let (x, y) = (at.0.rem_euclid(8), at.1.rem_euclid(8));
                if let Some(sq) = st.chunks[c].get_grid_square_mut(x, y, at.2) {
                    sq.erosion.get_or_insert_with(Default::default).do_nothing = true;
                }
            }
            self.touch_window_square(*at);
            return Ok(());
        }
        if let R::SquareModData { at, data } = r {
            let (x, y, z) = *at;
            let st = self.state.as_mut().ok_or("player world unavailable")?;
            if !can_change_chunks(st, *at, 0) {
                return Err("a chunk that is not written back".into());
            }
            let ci = st.chunk(x, y).ok_or("chunk not resident")?;
            let sq = st.chunks[ci].get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z);
            let save = &mut sq.ok_or("square not resident")?.save;
            save.get_or_insert_default().mod_data = Some(data.clone());
            let key = (x.div_euclid(8), y.div_euclid(8));
            if let Some(stream) = st.stream.as_mut() {
                stream.dirty.insert(key);
            }
            self.stream_touched.insert(key);
            self.interaction_dirty.insert(key);
            return Ok(());
        }
        if let R::Corpse { at, body } = r {
            return self.set_corpse(*at, body);
        }
        if let R::AddCorpse { at, body } = r {
            return self.add_corpse_unrebuilt(&corpses::CorpseDrop {
                deposited: false,
                at: *at,
                body: (**body).clone(),
                garments: Vec::new(),
                carried: Vec::new(),
                seed: 0,
            });
        }
        if let R::RemoveCorpse { at, place } = r {
            return self.remove_corpse(*at, *place);
        }
        if let R::AgeCorpse { at, place, now } = r {
            return self.age_corpse(*at, *place, now);
        }
        if let R::FillCorpse { at, place } = r {
            return self.explore_corpse(*at, *place);
        }
        if let R::Light { at, index, active } = r {
            return self.switch_light(*at, *index, *active);
        }
        if let R::GeneratorPower { at, on, range } = r {
            // the chunks it reaches keep its place. They need not be written for it: a load sets it again
            // (IsoGenerator.chunkLoaded). Only the lights are drawn anew
            let st = self.state.as_mut().ok_or("player world unavailable")?;
            for key in range.chunks(*at) {
                if let Some(c) = st.chunk(key.0 * 8, key.1 * 8) {
                    st.chunks[c].set_generator_pos(*at, *on);
                }
            }
            return Ok(());
        }
        if let R::Container { at, index, .. }
        | R::Overlay { at, index, .. }
        | R::Class { at, index, .. }
        | R::Unplugged { at, index, .. }
        | R::Component { at, index, .. } = r
        {
            return self.change_container(*at, *index, r);
        }
        let (R::Door { at, index, .. } | R::Curtain { at, index, .. }) = r else {
            return Err("not a change of an object".into());
        };
        let (x, y, z) = *at;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        if !can_change_chunks(st, *at, 0) {
            return Err("a chunk that is not written back".into());
        }
        // the session knows no vehicles
        let moves = matches!((r, st.get_grid_square(x, y, z).and_then(|q| q.objects.get(*index)).map(|o| &o.kind)),
            (R::Door { door, .. }, Some(ObjectKind::IsoDoor(d))) if d.open != door.open);
        if moves && st.vehicle_obstruction.ordinary(st, *at)? {
            return Err("a vehicle blocks the door".into());
        }
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("square not resident")?;
        let obj = sq.objects.get_mut(*index).ok_or("object removed")?;
        match (r, &mut obj.kind) {
            (R::Door { door, .. }, ObjectKind::IsoDoor(d)) if d.north == door.north => {
                d.open = door.open;
                d.locked = door.locked;
                d.locked_by_key = door.locked_by_key;
                d.key_id = door.key_id;
                obj.sprite = if d.open {
                    d.open_sprite
                } else {
                    d.closed_sprite
                };
            }
            (R::Curtain { open, .. }, ObjectKind::IsoCurtain(c)) => {
                c.open = *open;
                obj.sprite = if c.open {
                    c.open_sprite
                } else {
                    c.closed_sprite
                };
            }
            _ => return Err("object replaced".into()),
        }
        if let Some(save) = obj.save.as_mut() {
            save.sprite_id = obj
                .sprite
                .map(|s| st.world.sprites.sprite(s).id)
                .unwrap_or(-1);
            if let R::Door { door, .. } = r {
                save.key_id = door.key_id;
                if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Door { key_id, .. } =
                    &mut save.class
                {
                    *key_id = door.key_id;
                }
            }
        }
        sq.recalc_properties(&st.world.sprites);
        let key = (x.div_euclid(8), y.div_euclid(8));
        if let Some(stream) = st.stream.as_mut() {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
        Ok(())
    }

    /// A container a script changed, or the sprite that shows how full it is (container_follow).
    fn change_container(
        &mut self,
        (x, y, z): (i32, i32, i32),
        index: usize,
        r: &zomboid_engine::zombie::lua::exposed_doors::WorldRequest,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        if !can_change_chunks(st, (x, y, z), 0) {
            return Err("a chunk that is not written back".into());
        }
        if let (None, R::Overlay { .. }, Some(stream)) = (st.chunk(x, y), r, st.stream.as_mut()) {
            // a television plays in a chunk further away than this window
            stream.waiting_changes.insert(((x, y, z), index), r.clone());
            return Ok(());
        }
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("square not resident")?;
        let obj = sq.objects.get_mut(index).ok_or("object removed")?;
        // IsoTelevision.load forgets the picture of the screen, so no file is written for it
        let written = !(matches!(r, R::Overlay { .. })
            && matches!(
                obj.kind,
                zomboid_engine::zombie::iso::iso_object::ObjectKind::IsoTelevision
            ));
        let save = match r {
            R::Class { .. } | R::Unplugged { .. } => obj.save.get_or_insert_default(),
            _ => obj.save.as_mut().ok_or("object without containers")?,
        };
        match r {
            R::Class { class, .. } => save.class = (**class).clone(),
            R::Unplugged { unplugged, .. } => save.unplugged = *unplugged,
            R::Container {
                number, container, ..
            } => {
                // a mannequin's worn items, indexes into these, come before it as a `Class`
                let old = save
                    .containers
                    .get_mut(*number)
                    .ok_or("container removed")?;
                if old.r#type != container.r#type {
                    return Err("container replaced".into());
                }
                *old = (**container).clone();
            }
            R::Overlay { name, .. } => {
                save.overlay_sprite = name.as_deref().map(|n| st.world.sprites.get_sprite(n));
                save.overlay_sprite_color = None;
                // its picture: no chunk may have had this sprite yet
                if let (Some(name), Some(stream)) = (name, st.stream.as_mut()) {
                    if !self.atlas.sprites.contains_key(name) {
                        let missing = HashSet::from([name.clone()]);
                        stream
                            .append_sprites(
                                &mut self.atlas,
                                &mut self.pending_atlas_delta,
                                &missing,
                            )
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            R::Component { id, bytes, .. } => {
                let of = save.components.iter_mut().find(|(i, _)| i == id);
                of.ok_or("object without that component")?.1 = bytes.clone();
            }
            _ => return Err("not a change of a container".into()),
        }
        let key = (x.div_euclid(8), y.div_euclid(8));
        self.stream_touched.insert(key);
        if written {
            if let Some(stream) = st.stream.as_mut() {
                stream.dirty.insert(key);
            }
            self.interaction_dirty.insert(key);
        }
        Ok(())
    }

    /// An item a script put on the ground or took from it (floor_items).
    fn change_floor_item(
        &mut self,
        at: (i32, i32, i32),
        r: &zomboid_engine::zombie::lua::exposed_doors::WorldRequest,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
        let (x, y, z) = at;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        if !can_change_chunks(st, at, 0) {
            return Err("a chunk that is not written back".into());
        }
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("square not resident")?;
        match r {
            R::AddFloorItem { save, .. } => {
                sq.add_floor_object(&mut st.world.sprites, None, (**save).clone());
            }
            R::RemoveFloorItem { id, .. } => {
                let index = sq
                    .objects
                    .iter()
                    .position(|o| o.floor_item_id() == Some(*id))
                    .ok_or("ground item gone")?;
                sq.remove_object(index);
            }
            _ => return Err("not a change of a ground item".into()),
        }
        let key = (x.div_euclid(8), y.div_euclid(8));
        if let Some(stream) = st.stream.as_mut() {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
        Ok(())
    }

    /// A square of the loaded world.
    pub fn square(
        &self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare> {
        self.state.as_ref()?.get_grid_square(x, y, z)
    }

    /// An object a script put on a square, changed or took away (`zombie::lua::building`). A square the session made
    /// for it is made here too, as IsoCell.createNewGridSquare and EnsureSurroundNotNull do.
    fn change_built_object(
        &mut self,
        at: (i32, i32, i32),
        r: &zomboid_engine::zombie::lua::exposed_doors::WorldRequest,
    ) -> Result<(), String> {
        use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
        let (x, y, z) = at;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        if !can_change_chunks(st, at, 0) {
            return Err("a chunk that is not written back".into());
        }
        if let (None, R::SetObject { index, .. }, Some(stream)) =
            (st.chunk(x, y), r, st.stream.as_mut())
        {
            stream.waiting_changes.insert((at, *index), r.clone());
            return Ok(());
        }
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        let (cx, cy) = (x.rem_euclid(8), y.rem_euclid(8));
        let mut touched = vec![(x.div_euclid(8), y.div_euclid(8))];
        if st.chunks[ci].get_grid_square_mut(cx, cy, z).is_none() {
            if !matches!(r, R::AddObject { .. }) {
                return Err("square not resident".into());
            }
            let around = zomboid_engine::zombie::lua::building::around();
            for (dx, dy) in std::iter::once((0, 0)).chain(around) {
                let (nx, ny) = (x + dx, y + dy);
                // a neighbour in a chunk that cannot change stays as it is
                if !can_change_chunks(st, (nx, ny, z), 0) {
                    continue;
                }
                let Some(ci) = st.chunk(nx, ny) else { continue };
                let (cx, cy) = (nx.rem_euclid(8), ny.rem_euclid(8));
                if st.chunks[ci].get_grid_square_mut(cx, cy, z).is_none() {
                    let mut q = IsoGridSquare::new(nx, ny, z);
                    q.chunk_loaded = true;
                    st.chunks[ci].set_square(cx, cy, z, Some(q));
                    let key = (nx.div_euclid(8), ny.div_euclid(8));
                    if !touched.contains(&key) {
                        touched.push(key);
                    }
                }
            }
        }
        let sprites = &mut st.world.sprites;
        let sq = st.chunks[ci]
            .get_grid_square_mut(cx, cy, z)
            .ok_or("square not resident")?;
        let previous = calculate_square_flags(Some(sq));
        match r {
            R::AddObject { index, object, .. } => {
                if *index > sq.objects.len() {
                    return Err("square changed".into());
                }
                let object = object.resolve(sprites);
                sq.insert_object(*index, object);
            }
            R::SetObject { index, object, .. } => {
                let now = sq.objects.get_mut(*index).ok_or("object removed")?;
                object.apply(sprites, now)?;
            }
            R::RemoveObject { index, .. } => {
                if *index >= sq.objects.len() {
                    return Err("object removed".into());
                }
                sq.remove_object(*index);
            }
            _ => return Err("not a change of a built object".into()),
        }
        sq.recalc_properties(sprites);
        let change = SquareChange {
            at,
            removal: matches!(r, R::RemoveObject { .. }),
            flags: calculate_square_flags(Some(sq)),
        };
        if change.flags != previous && !matches!(r, R::SetObject { .. }) {
            self.region_square_changed(change);
        }
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        // its pictures: no chunk may have had this sprite yet
        if let (R::AddObject { object, .. } | R::SetObject { object, .. }, Some(stream)) =
            (r, st.stream.as_mut())
        {
            let names = std::iter::once(&object.sprite).chain(&object.others);
            let missing = names.flatten();
            let missing = missing
                .filter(|n| !self.atlas.sprites.contains_key(*n))
                .cloned()
                .collect();
            stream
                .append_sprites(&mut self.atlas, &mut self.pending_atlas_delta, &missing)
                .map_err(|e| e.to_string())?;
        }
        st.levels = (st.levels.0.min(z), st.levels.1.max(z));
        for key in touched {
            if let Some(stream) = st.stream.as_mut() {
                stream.dirty.insert(key);
            }
            self.stream_touched.insert(key);
            self.interaction_dirty.insert(key);
        }
        Ok(())
    }

    /// `WorldStreamState::waiting_changes` of the chunks that are here now.
    fn make_waiting_changes(&mut self) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        let index = &st.chunk_index;
        let Some(stream) = st.stream.as_mut() else {
            return;
        };
        let here: Vec<_> = (stream.waiting_changes.keys())
            .filter(|((x, y, _), _)| index.contains_key(&(x.div_euclid(8), y.div_euclid(8))))
            .copied()
            .collect();
        let changes: Vec<_> = (here.iter())
            .filter_map(|k| Some((*k, stream.waiting_changes.remove(k)?)))
            .collect();
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest as R;
        for ((at, index), r) in changes {
            let made = match r {
                R::Overlay { .. } => self.change_container(at, index, &r),
                _ => self.change_built_object(at, &r),
            };
            if let Err(e) = made {
                log::error!("a script's change of a chunk that came in, {r:?}: {e}");
            }
        }
    }

    /// zombie.iso.areas.isoregion.IsoRegions.squareChanged: the files wait for the save of the changed chunks, where the
    /// original's worker thread writes them at once.
    /// NOT PORTED: the changes that are no request of a script (what zombies break).
    fn region_square_changed(&mut self, change: SquareChange) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        let stream = st.stream.as_ref().filter(|s| s.persist_worldgen);
        let Some(save) = stream.and_then(|s| s.save.as_ref()) else {
            return;
        };
        let worker = self.iso_regions.get_or_insert_with(|| {
            let mut w = IsoRegionWorker::new();
            if let Err(e) = w.load_folder(&save.dir.join("isoregiondata")) {
                log::warn!("isoregiondata: {e}");
            }
            w
        });
        let chunk = |wx: i32, wy: i32| st.chunk(wx * 8, wy * 8).map(|c| &st.chunks[c]);
        let files = worker.square_changed(change, START_CHUNK_GRID_WIDTH, chunk);
        self.iso_region_files.extend(files);
    }

    /// Explicit object interaction, for ISBarricadeAction:start closing
    /// its selected door. Uses the original closed edge and identical lock/
    /// obstruction order; does not select another door at the actor's side.
    pub fn close_door_for_metal_unrebuilt(
        &mut self,
        site: metal_barricade::DoorMetalTarget,
    ) -> Result<bool, String> {
        let target = site.door;
        if self.observe_door_metal(site)? != site
            || !target.open
            || target.outcome != DoorOutcome::Toggle
        {
            return Err("open door cannot be closed for metal action".into());
        }
        self.apply_checked_door_toggle(target)
    }

    fn apply_checked_door_toggle(&mut self, target: DoorTarget) -> Result<bool, String> {
        if target.outcome == DoorOutcome::IncompleteGroup {
            return Ok(false);
        }
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let (x, y, z) = target.square;
        // a door of several squares (4 at most in a row) can stand on two chunks
        if (target.double_door || target.garage) && !can_change_chunks(st, target.square, 4) {
            return Err("a part of the door stands on a chunk that is not written back".into());
        }
        if target.double_door && target.outcome == DoorOutcome::Toggle {
            let group = double_door::resolve_group(st, target.square, target.object_index)?;
            let touched = double_door::toggle_group(st, &group)?;
            for key in touched {
                if let Some(stream) = st.stream.as_mut() {
                    stream.dirty.insert(key);
                }
                self.stream_touched.insert(key);
                self.interaction_dirty.insert(key);
            }
            return Ok(true);
        }
        if target.garage && target.outcome == DoorOutcome::Toggle {
            let group = garage::resolve_group(st, target.square, target.object_index)?;
            let touched = garage::toggle_group(st, &group)?;
            let ci = st.chunk(x, y).ok_or("garage chunk not resident")?;
            let sq = st.chunks[ci]
                .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
                .ok_or("garage square not resident")?;
            let obj = &mut sq.objects[target.object_index];
            if let ObjectKind::IsoDoor(d) = &mut obj.kind {
                d.key_id = target.resolved_key_id;
            }
            if let Some(save) = obj.save.as_mut() {
                save.key_id = target.resolved_key_id;
                if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Door { key_id, .. } =
                    &mut save.class
                {
                    *key_id = target.resolved_key_id;
                }
            }
            for key in touched {
                if let Some(stream) = st.stream.as_mut() {
                    stream.dirty.insert(key);
                }
                self.stream_touched.insert(key);
                self.interaction_dirty.insert(key);
            }
            return Ok(true);
        }
        let ci = st.chunk(x, y).ok_or("door chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("door square not resident")?;
        let obj = sq
            .objects
            .get_mut(target.object_index)
            .ok_or("door object removed")?;
        let (open, locked, locked_by_key, key_id, closed_sprite, open_sprite) = match &mut obj.kind
        {
            ObjectKind::IsoDoor(d) if !target.thumpable => (
                &mut d.open,
                &mut d.locked,
                &mut d.locked_by_key,
                &mut d.key_id,
                d.closed_sprite,
                d.open_sprite,
            ),
            ObjectKind::IsoThumpable(d) if target.thumpable && d.is_door => (
                &mut d.open,
                &mut d.locked,
                &mut d.locked_by_key,
                &mut d.key_id,
                d.closed_sprite,
                d.open_sprite,
            ),
            _ => return Err("door object replaced".into()),
        };
        let changed = target.outcome == DoorOutcome::Toggle
            || *key_id != target.resolved_key_id
            || *locked != target.next_locked
            || *locked_by_key != target.next_locked_by_key;
        *key_id = target.resolved_key_id;
        *locked = target.next_locked;
        *locked_by_key = target.next_locked_by_key;
        if target.outcome != DoorOutcome::Toggle {
            log::info!(
                "door {:?} object {}: {:?}",
                target.square,
                target.object_index,
                target.outcome
            );
        } else {
            *open = !*open;
            obj.sprite = if *open { open_sprite } else { closed_sprite };
        }
        if !changed {
            return Ok(false);
        }
        if let Some(save) = obj.save.as_mut() {
            save.key_id = *key_id;
            save.sprite_id = obj
                .sprite
                .map(|s| st.world.sprites.sprite(s).id)
                .unwrap_or(-1);
            if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Door {
                key_id: stored, ..
            } = &mut save.class
            {
                *stored = *key_id;
            }
        }
        sq.recalc_properties(&st.world.sprites);
        let key = (x.div_euclid(8), y.div_euclid(8));
        if let Some(stream) = st.stream.as_mut() {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
        Ok(true)
    }

    /// zombie.iso.objects.IsoWindow.canClimbThrough: intact open windows or
    /// destroyed windows; injury decision is owned by the character controller.
    pub fn window_climb_span(
        &self,
        target: WindowTarget,
    ) -> std::result::Result<TraversalSpan, String> {
        self.window_climb_floor(target).map(|_| target.span)
    }

    /// zombie.iso.objects.IsoWindow.canClimbThrough: whether the climb ends on a floor (else it is a fall).
    pub fn window_climb_floor(&self, target: WindowTarget) -> std::result::Result<bool, String> {
        self.revalidate_window(target)?;
        if target.barricade.is_some() || target.opposite_barricade.is_some() {
            return Err("window is barricaded".into());
        }
        if !target.open && !target.smashed {
            return Err("window is closed".into());
        }
        if self.window_invincible(target) {
            return Err("invincible window".into());
        }
        window_passable(
            self.state.as_ref().ok_or("player world unavailable")?,
            target,
        )
    }

    /// zombie.ai.states.ClimbThroughWindowState.getClimbThroughWindowPositioningParams:
    /// resolve the actual player landing beyond a row of solidtrans obstacles.
    /// The window identity span remains adjacent; the returned span is for the
    /// counter animation and must not be used as an unrestricted collision bypass.
    pub fn window_climb_positioning(
        &self,
        target: WindowTarget,
    ) -> std::result::Result<(TraversalSpan, bool), String> {
        use IsoDirections as D;
        use IsoFlagType as F;
        self.window_climb_floor(target)?;
        let (start, opposite) = target.span;
        let dir = if start == target.square {
            if target.north {
                D::N
            } else {
                D::W
            }
        } else {
            if target.north {
                D::S
            } else {
                D::E
            }
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let alias = &st.world.alias;
        let mut sq = st
            .get_grid_square(opposite.0, opposite.1, opposite.2)
            .ok_or("window destination not resident")?;
        let direct = Ok((target.span, false));
        if !sq.has(F::solidtrans) {
            return direct;
        }
        // getFreeSquareAfterObstacles; without a free square behind them the obstacles are not one
        loop {
            let Some(next) = st.get_grid_square(
                sq.x.wrapping_add(dir.dx()),
                sq.y.wrapping_add(dir.dy()),
                sq.z,
            ) else {
                return direct;
            };
            let owner = if matches!(dir, D::N | D::W) { sq } else { next };
            let sm = &st.world.sprites;
            if sq.is_something_to(next, st)
                || owner.objects.iter().any(|o| match &o.kind {
                    ObjectKind::IsoWindowFrame { north } => *north == target.north,
                    // IsoThumpable.isWindow
                    ObjectKind::IsoThumpable(t) => {
                        t.north == target.north
                            && o.sprite.is_some_and(|s| {
                                let p = &sm.sprite(s).properties;
                                p.has(F::WindowN) || p.has(F::WindowW)
                            })
                    }
                    _ => false,
                })
                || !next.treat_as_solid_floor(alias)
                || next.has(F::solid)
            {
                return direct;
            }
            if !next.has(F::solidtrans) {
                return Ok(((start, (next.x, next.y, next.z)), true));
            }
            if next.has(F::water) {
                return direct;
            }
            sq = next;
        }
    }

    fn validated_counter_span(&self, span: TraversalSpan) -> bool {
        let (a, b) = span;
        if a.2 != b.2 || a.0.abs_diff(b.0) + a.1.abs_diff(b.1) <= 1 {
            return false;
        }
        let dir = match (b.0.cmp(&a.0), b.1.cmp(&a.1)) {
            (std::cmp::Ordering::Equal, std::cmp::Ordering::Less) => IsoDirections::N,
            (std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => IsoDirections::S,
            (std::cmp::Ordering::Less, std::cmp::Ordering::Equal) => IsoDirections::W,
            (std::cmp::Ordering::Greater, std::cmp::Ordering::Equal) => IsoDirections::E,
            _ => return false,
        };
        self.window_in_direction(a, dir)
            .ok()
            .flatten()
            .is_some_and(|t| self.window_climb_positioning(t) == Ok((span, true)))
    }

    /// zombie.iso.objects.IsoWindow.ToggleWindow: mutate the exact checked
    /// object at the animation event, invalidate the resident presentation.
    pub fn toggle_window(&mut self, target: WindowTarget) -> std::result::Result<(), String> {
        self.toggle_window_unrebuilt(target)?;
        self.rebuild();
        Ok(())
    }

    /// Worker-side mutation; stream_snapshot rebuilds this chunk and its neighbours.
    pub fn toggle_window_unrebuilt(
        &mut self,
        target: WindowTarget,
    ) -> std::result::Result<(), String> {
        self.mutate_window_object_unrebuilt(target, WindowObjectMutation::Toggle)
    }

    /// Apply exactly the event's intended resulting state; never reinterpret a
    /// duplicate success event as a toggle in the opposite direction.
    pub fn mutate_window(
        &mut self,
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
    ) -> std::result::Result<(), String> {
        self.mutate_window_unrebuilt(target, mutation)?;
        self.rebuild();
        Ok(())
    }

    pub fn mutate_window_unrebuilt(
        &mut self,
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::characters::player_window::WindowMutation;
        match mutation {
            WindowMutation::Toggle { open } => {
                if target.open == open {
                    return Err("window success event does not change expected open state".into());
                }
                self.toggle_window_unrebuilt(target)
            }
            WindowMutation::BreakLock => self.break_window_lock_unrebuilt(target),
            WindowMutation::Smash { floor_glass } => {
                self.smash_window_unrebuilt(target, floor_glass)
            }
            WindowMutation::RemoveGlass => self.remove_window_glass_unrebuilt(target),
            WindowMutation::ToggleCurtain => self.mutate_window_curtain_unrebuilt(target, 0),
            WindowMutation::AddSheet => self.mutate_window_curtain_unrebuilt(target, 1),
            WindowMutation::RemoveSheet => self.mutate_window_curtain_unrebuilt(target, 2),
            WindowMutation::Barricade { plank_health } => {
                self.mutate_window_barricade_unrebuilt(target, Some(plank_health))
            }
            WindowMutation::Unbarricade => self.mutate_window_barricade_unrebuilt(target, None),
            WindowMutation::MetalWorkReady => {
                Err("metal action requires validated staged inventory".into())
            }
        }
    }

    /// Read-only action preflight. Timed-action callers must also retain the
    /// expected target and validate inventory, tools, and actor state themselves.
    pub fn validate_window_mutation(
        &self,
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        self.revalidate_window(target)?;
        let side = target.span.0;
        let dir = if target.square == side {
            if target.north {
                IsoDirections::N
            } else {
                IsoDirections::W
            }
        } else {
            if target.north {
                IsoDirections::S
            } else {
                IsoDirections::E
            }
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let sm = &st.world.sprites;
        match mutation {
            M::Toggle { open }
                if target.open != open
                    && !target.smashed
                    && !target.perma_locked
                    && target.health > 0
                    && target.barricade.is_none() =>
            {
                Ok(())
            }
            M::BreakLock
                if !target.perma_locked
                    && target.locked
                    && target.exterior
                    && !target.open
                    && !target.smashed
                    && target.barricade.is_none() =>
            {
                Ok(())
            }
            M::Smash { floor_glass } => {
                let spawn = self.window_smash_spawns_glass(target)?;
                if spawn == floor_glass.is_some() && floor_glass.is_none_or(|i| i < 4) {
                    Ok(())
                } else {
                    Err("smash event glass variant disagrees with original debris preflight".into())
                }
            }
            M::RemoveGlass if target.smashed && !target.glass_removed => {
                let sprite = target
                    .glass_removed_sprite_id
                    .and_then(|id| sm.get_sprite_by_id(id))
                    .ok_or("missing glass-removed sprite")?;
                if sm.sprite(sprite).name.is_none()
                    || !sm.sprite(sprite).properties.has(if target.north {
                        IsoFlagType::windowN
                    } else {
                        IsoFlagType::windowW
                    })
                {
                    Err("invalid glass-removed sprite".into())
                } else {
                    Ok(())
                }
            }
            M::ToggleCurtain if target.curtain.is_some_and(|c| c.square == side) => Ok(()),
            M::RemoveSheet
                if target.curtain.is_some_and(|c| {
                    c.square == side
                        && (side != target.square || c.object_index > target.object_index)
                }) =>
            {
                Ok(())
            }
            M::AddSheet if target.curtain.is_none() => {
                let base = curtain_tile_index(dir);
                if [base, base + 4].into_iter().all(|i| {
                    sm.named_map
                        .get(&format!("fixtures_windows_curtains_01_{i}"))
                        .is_some_and(|s| sm.sprite(*s).tile_type == curtain_type(dir))
                }) {
                    Ok(())
                } else {
                    Err("missing original sheet sprites".into())
                }
            }
            M::Barricade { plank_health } if (1..=i16::MAX as i32).contains(&plank_health) => {
                let count = target.barricade.map_or(0, |b| b.num_planks());
                if target.barricade.is_none_or(|b| b.is_wooden())
                    && count < 4
                    && sm
                        .named_map
                        .contains_key(&plank_sprite_name(dir, count + 1))
                {
                    Ok(())
                } else {
                    Err("full barricade or missing original plank sprite".into())
                }
            }
            M::Unbarricade => {
                let b = target.barricade.ok_or("no character-side barricade")?;
                if !b.is_wooden() {
                    return Err("metal barricade removal action not ported".into());
                }
                let count = b.num_planks();
                if count == 1 && (side != target.square || b.object_index > target.object_index)
                    || count > 1
                        && sm
                            .named_map
                            .contains_key(&plank_sprite_name(dir, count - 1))
                {
                    Ok(())
                } else {
                    Err("invalid removal or missing original plank sprite".into())
                }
            }
            _ => Err("window action is unsupported in current state".into()),
        }
    }

    /// Record a modified square in both the native state and streamer cache.
    fn touch_window_square(&mut self, coords: (i32, i32, i32)) {
        let key = (coords.0.div_euclid(8), coords.1.div_euclid(8));
        if let Some(stream) = self.state.as_mut().and_then(|st| st.stream.as_mut()) {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
    }

    /// IsoWindow.WeaponHit(owner,null) -> damage(100,owner).
    /// The player action separately applies the original hand injury.
    fn window_smash_plan(
        &self,
        target: WindowTarget,
    ) -> std::result::Result<(SpriteRef, Vec<usize>, bool), String> {
        self.revalidate_window(target)?;
        if target.open
            || target.smashed
            || target.health <= 0
            || target.health > 100
            || target.barricade.is_some()
            || self.window_invincible(target)
        {
            return Err(
                "smash requires an intact closed window without a barricade on this side".into(),
            );
        }
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let owner = target.square;
        let debris_square = target.span.1; // addBrokenGlass(owner): opposite the actor.
        let (smashed, remove_indices, add_debris) = {
            let sm = &st.world.sprites;
            let sq = st
                .get_grid_square(owner.0, owner.1, owner.2)
                .ok_or("window square not resident")?;
            let obj = &sq.objects[target.object_index];
            let ObjectKind::IsoWindow(w) = &obj.kind else {
                return Err("window replaced".into());
            };
            let smashed = w.smashed_sprite.ok_or("missing smashed sprite")?;
            let removed = w
                .glass_removed_sprite
                .ok_or("missing glass-removed sprite")?;
            if [smashed, removed].into_iter().any(|s| {
                sm.sprite(s).name.as_ref().is_none()
                    || !sm.sprite(s).properties.has(if target.north {
                        IsoFlagType::windowN
                    } else {
                        IsoFlagType::windowW
                    })
            }) {
                return Err("invalid damaged window sprites".into());
            }
            // IsoGridSquare.removeGlassAttachments: same square only.
            let indices: Vec<_> = sq
                .objects
                .iter()
                .enumerate()
                .filter_map(|(i, o)| {
                    if i == target.object_index {
                        return None;
                    }
                    let s = sm.sprite(o.sprite?);
                    let p = &s.properties;
                    let alias = &st.world.alias;
                    let attached = p.has_str(alias, "AttachedToGlass");
                    let wall_object = p.has_str(alias, "IsMoveAble")
                        && (p.has_str(alias, "IsHigh")
                            || p.get(alias, "MoveType") == Some("WallObject"));
                    let facing = p.get(alias, "Facing");
                    let light = matches!(o.kind, ObjectKind::IsoLightSwitch)
                        && wall_object
                        && if target.north {
                            matches!(facing, Some("N" | "S"))
                        } else {
                            matches!(facing, Some("W" | "E"))
                        };
                    (attached || light).then_some(i)
                })
                .collect();
            // This slice uses original square/object indices as stable handles.
            // Do not silently retarget a pending action if removal would shift it.
            if indices.iter().any(|i| *i < target.object_index) {
                return Err("glass attachment removal would shift the window identity".into());
            }
            let dest = st
                .get_grid_square(debris_square.0, debris_square.1, debris_square.2)
                .ok_or("debris square not resident")?;
            let add = dest.is_free(false, false)
                && !dest
                    .objects
                    .iter()
                    .any(|o| o.special && matches!(o.kind, ObjectKind::IsoBrokenGlass));
            if add && (0..4).any(|i| !sm.named_map.contains_key(&format!("brokenglass_1_{i}"))) {
                return Err("missing original broken glass sprites".into());
            }
            (smashed, indices, add)
        };
        Ok((smashed, remove_indices, add_debris))
    }

    /// Exact preflight for the conditional IsoBrokenGlass constructor Rand.Next(4).
    pub fn window_smash_spawns_glass(
        &self,
        target: WindowTarget,
    ) -> std::result::Result<bool, String> {
        self.window_smash_plan(target).map(|(_, _, spawn)| spawn)
    }

    pub fn smash_window_unrebuilt(
        &mut self,
        target: WindowTarget,
        floor_glass: Option<u8>,
    ) -> std::result::Result<(), String> {
        let (smashed, remove_indices, add_debris) = self.window_smash_plan(target)?;
        if add_debris != floor_glass.is_some() || floor_glass.is_some_and(|i| i >= 4) {
            return Err(
                "smash event glass variant disagrees with original debris preflight".into(),
            );
        }
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let owner = target.square;
        let debris_square = target.span.1;
        let debris_sprite =
            floor_glass.map(|i| st.world.sprites.named_map[&format!("brokenglass_1_{i}")]);
        {
            let ci = st
                .chunk(owner.0, owner.1)
                .ok_or("window chunk not resident")?;
            let sq = st.chunks[ci]
                .get_grid_square_mut(owner.0.rem_euclid(8), owner.1.rem_euclid(8), owner.2)
                .ok_or("window square not resident")?;
            let obj = &mut sq.objects[target.object_index];
            let ObjectKind::IsoWindow(w) = &mut obj.kind else {
                return Err("window replaced".into());
            };
            w.health = 0;
            w.smashed = true;
            obj.sprite = Some(smashed);
            if let Some(attachments) = obj.attached_anim_sprite.as_mut() {
                attachments.retain(|s| {
                    !st.world
                        .sprites
                        .sprite(*s)
                        .properties
                        .has_str(&st.world.alias, "AttachedToGlass")
                });
            }
            for index in remove_indices.into_iter().rev() {
                sq.remove_object(index);
            }
            sq.recalc_properties(&st.world.sprites);
        }
        if let Some(sprite) = debris_sprite {
            let ci = st
                .chunk(debris_square.0, debris_square.1)
                .ok_or("debris chunk not resident")?;
            let sq = st.chunks[ci]
                .get_grid_square_mut(
                    debris_square.0.rem_euclid(8),
                    debris_square.1.rem_euclid(8),
                    debris_square.2,
                )
                .ok_or("debris square not resident")?;
            let mut glass = zomboid_engine::zombie::iso::iso_object::IsoObject::new(
                ObjectKind::IsoBrokenGlass,
                Some(sprite),
            );
            glass.special = true;
            sq.objects.push(glass);
            sq.recalc_properties(&st.world.sprites);
        }
        self.touch_window_square(owner);
        if add_debris {
            self.touch_window_square(debris_square);
        }
        Ok(())
    }

    fn mutate_window_curtain_unrebuilt(
        &mut self,
        target: WindowTarget,
        action: u8,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::iso::iso_object::{IsoCurtain, IsoObject};
        self.revalidate_window(target)?;
        let side = target.span.0;
        let dir = if target.square == side {
            if target.north {
                IsoDirections::N
            } else {
                IsoDirections::W
            }
        } else {
            if target.north {
                IsoDirections::S
            } else {
                IsoDirections::E
            }
        };
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let ci = st
            .chunk(side.0, side.1)
            .ok_or("curtain chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(side.0.rem_euclid(8), side.1.rem_euclid(8), side.2)
            .ok_or("curtain square not resident")?;
        match action {
            1 => {
                if target.curtain.is_some() {
                    return Err("window already has a curtain".into());
                }
                // IsoWindow.addSheet(chr): side of the actor; new sheet starts open.
                let base = curtain_tile_index(dir);
                let sprite = |index| {
                    st.world
                        .sprites
                        .named_map
                        .get(&format!("fixtures_windows_curtains_01_{index}"))
                        .copied()
                        .ok_or("missing original sheet sprite")
                };
                let (closed, open) = (sprite(base)?, sprite(base + 4)?);
                if [closed, open]
                    .into_iter()
                    .any(|s| st.world.sprites.sprite(s).tile_type != curtain_type(dir))
                {
                    return Err("invalid sheet sprite direction".into());
                }
                let mut obj = IsoObject::new(
                    ObjectKind::IsoCurtain(IsoCurtain {
                        north: target.north,
                        open: true,
                        closed_sprite: Some(closed),
                        open_sprite: Some(open),
                    }),
                    Some(open),
                );
                obj.special = true;
                obj.outline_on_mouseover = true;
                sq.objects.push(obj);
            }
            0 | 2 => {
                let curtain = target.curtain.ok_or("window has no curtain")?;
                if curtain.square != side {
                    return Err("curtain is on the opposite side of the window".into());
                }
                if action == 0 {
                    let obj = &mut sq.objects[curtain.object_index];
                    let ObjectKind::IsoCurtain(c) = &mut obj.kind else {
                        return Err("curtain replaced".into());
                    };
                    c.open = !c.open;
                    obj.sprite = if c.open {
                        c.open_sprite
                    } else {
                        c.closed_sprite
                    };
                } else {
                    if side == target.square && curtain.object_index < target.object_index {
                        return Err("curtain removal would shift the window identity".into());
                    }
                    sq.remove_object(curtain.object_index);
                }
            }
            _ => return Err("invalid curtain mutation".into()),
        }
        sq.recalc_properties(&st.world.sprites);
        self.touch_window_square(side);
        Ok(())
    }

    fn mutate_window_barricade_unrebuilt(
        &mut self,
        target: WindowTarget,
        health: Option<i32>,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::iso::iso_object::{IsoBarricade, IsoObject};
        self.revalidate_window(target)?;
        let side = target.span.0;
        let dir = if target.square == side {
            if target.north {
                IsoDirections::N
            } else {
                IsoDirections::W
            }
        } else {
            if target.north {
                IsoDirections::S
            } else {
                IsoDirections::E
            }
        };
        if target.barricade.is_some_and(|b| !b.is_wooden()) {
            return Err("metal barricade action not ported".into());
        }
        let mut planks = target.barricade.map_or([0; 4], |b| b.plank_health);
        match health {
            Some(health) if health > 0 && health <= i16::MAX as i32 => {
                let slot = planks
                    .iter_mut()
                    .find(|h| **h <= 0)
                    .ok_or("wood barricade already has four planks")?;
                *slot = health;
            }
            Some(_) => return Err("invalid original plank health".into()),
            None => {
                *planks
                    .iter_mut()
                    .rev()
                    .find(|h| **h > 0)
                    .ok_or("no character-side plank to remove")? = 0;
            }
        }
        let count = planks.iter().filter(|h| **h > 0).count();
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let sprite = if count > 0 {
            Some(
                *st.world
                    .sprites
                    .named_map
                    .get(&plank_sprite_name(dir, count))
                    .ok_or("missing original barricade sprite")?,
            )
        } else {
            None
        };
        let ci = st
            .chunk(side.0, side.1)
            .ok_or("barricade chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(side.0.rem_euclid(8), side.1.rem_euclid(8), side.2)
            .ok_or("barricade square not resident")?;
        if let Some(old) = target.barricade {
            if count == 0 {
                if side == target.square && old.object_index < target.object_index {
                    return Err("barricade removal would shift the window identity".into());
                }
                sq.remove_object(old.object_index);
            } else {
                let obj = &mut sq.objects[old.object_index];
                let ObjectKind::IsoBarricade(b) = &mut obj.kind else {
                    return Err("barricade replaced".into());
                };
                b.plank_health = planks;
                obj.sprite = sprite;
            }
        } else {
            let mut obj = IsoObject::new(
                ObjectKind::IsoBarricade(IsoBarricade {
                    direction: dir,
                    plank_health: planks,
                    metal_health: 0,
                    metal_bar_health: 0,
                }),
                sprite,
            );
            obj.special = true;
            // IsoBarricade.getNewBarricadeIndex: after owner window, or
            // before matching opposite curtain, otherwise after floor.
            let index = if side == target.square {
                target.object_index + 1
            } else if let Some(c) = target.curtain.filter(|c| c.square == side) {
                c.object_index
            } else {
                sq.objects
                    .iter()
                    .rposition(|o| o.has_property(&st.world.sprites, IsoFlagType::solidfloor))
                    .map_or(sq.objects.len(), |i| i + 1)
            };
            sq.insert_object(index, obj);
        }
        sq.recalc_properties(&st.world.sprites);
        self.touch_window_square(side);
        Ok(())
    }

    /// OpenWindowState.onAttemptFinished: BreakLockOnWindow jams the window
    /// permanently. It does not clear locked or change the sprite/open state.
    pub fn break_window_lock(&mut self, target: WindowTarget) -> std::result::Result<(), String> {
        self.break_window_lock_unrebuilt(target)?;
        self.rebuild();
        Ok(())
    }

    pub fn break_window_lock_unrebuilt(
        &mut self,
        target: WindowTarget,
    ) -> std::result::Result<(), String> {
        self.mutate_window_object_unrebuilt(target, WindowObjectMutation::BreakLock)
    }

    /// ISRemoveBrokenGlass.complete -> IsoWindow.removeBrokenGlass:
    /// clear glass at successful timed-action completion, not at its start.
    pub fn remove_window_glass(&mut self, target: WindowTarget) -> std::result::Result<(), String> {
        self.remove_window_glass_unrebuilt(target)?;
        self.rebuild();
        Ok(())
    }

    pub fn remove_window_glass_unrebuilt(
        &mut self,
        target: WindowTarget,
    ) -> std::result::Result<(), String> {
        self.mutate_window_object_unrebuilt(target, WindowObjectMutation::RemoveGlass)
    }

    fn mutate_window_object_unrebuilt(
        &mut self,
        target: WindowTarget,
        mutation: WindowObjectMutation,
    ) -> std::result::Result<(), String> {
        self.revalidate_window(target)?;
        match mutation {
            WindowObjectMutation::Toggle if target.perma_locked || target.smashed => {
                return Err("cannot toggle permanently locked or destroyed window".into())
            }
            WindowObjectMutation::Toggle if target.barricade.is_some() => {
                return Err("character-side barricade blocks window toggle".into())
            }
            WindowObjectMutation::BreakLock
                if target.perma_locked
                    || !target.locked
                    || !target.exterior
                    || target.open
                    || target.smashed =>
            {
                return Err(
                    "lock break requires a closed, exterior-facing locked intact window".into(),
                )
            }
            WindowObjectMutation::BreakLock if target.barricade.is_some() => {
                return Err("character-side barricade blocks window attempt".into())
            }
            WindowObjectMutation::RemoveGlass if !target.smashed || target.glass_removed => {
                return Err("glass removal requires a smashed window with remaining glass".into())
            }
            _ => {}
        }
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let (x, y, z) = target.square;
        let ci = st.chunk(x, y).ok_or("window chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("window square not resident")?;
        let obj = sq
            .objects
            .get_mut(target.object_index)
            .ok_or("window object removed")?;
        let ObjectKind::IsoWindow(w) = &mut obj.kind else {
            return Err("window object replaced".into());
        };
        match mutation {
            WindowObjectMutation::Toggle => {
                // ToggleWindow itself does not check locked: the animation's
                // outcome already decided success, including interior unlock.
                w.locked = false;
                w.open = !w.open;
                obj.sprite = if w.open {
                    w.open_sprite
                } else {
                    w.closed_sprite
                };
            }
            WindowObjectMutation::BreakLock => w.perma_locked = true,
            WindowObjectMutation::RemoveGlass => {
                let sprite = w
                    .glass_removed_sprite
                    .ok_or("missing glass-removed sprite")?;
                let def = st.world.sprites.sprite(sprite);
                if def.name.is_none()
                    || !def.properties.has(if w.north {
                        IsoFlagType::windowN
                    } else {
                        IsoFlagType::windowW
                    })
                {
                    return Err("invalid glass-removed sprite".into());
                }
                w.glass_removed = true;
                obj.sprite = Some(sprite);
            }
        }
        sq.recalc_properties(&st.world.sprites);
        let key = (x.div_euclid(8), y.div_euclid(8));
        if let Some(stream) = st.stream.as_mut() {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
        Ok(())
    }

    /// Deterministic real map fixture search for an ordinary window.
    pub fn find_window_fixture(&self) -> Option<(Mover, IsoDirections, WindowTarget)> {
        self.find_window_fixture_matching(|t| {
            !t.locked
                && !t.perma_locked
                && !t.smashed
                && t.barricade.is_none()
                && t.opposite_barricade.is_none()
                && window_passable(self.state.as_ref().unwrap(), t) == Ok(true)
        })
    }

    /// Fixture for the complete ordinary smash/sheet/wooden barricade trace.
    pub fn find_window_aux_fixture(&self) -> Option<(Mover, IsoDirections, WindowTarget)> {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        self.find_window_fixture_matching(|t| {
            !t.open
                && !t.smashed
                && t.curtain.is_none()
                && t.barricade.is_none()
                && t.opposite_barricade.is_none()
                && self.window_smash_spawns_glass(t).is_ok()
                && self.validate_window_mutation(t, M::AddSheet).is_ok()
                && self
                    .validate_window_mutation(t, M::Barricade { plank_health: 1000 })
                    .is_ok()
        })
    }

    /// IsoGridSquare.getBrokenGlass: inspect specialObjects, not all objects.
    /// Includes saved glass for the footwear injury rule; no mutation here.
    pub fn has_floor_glass(&self, coords: (i32, i32, i32)) -> bool {
        self.state
            .as_ref()
            .and_then(|st| st.get_grid_square(coords.0, coords.1, coords.2))
            .is_some_and(|sq| {
                sq.objects
                    .iter()
                    .any(|o| o.special && matches!(o.kind, ObjectKind::IsoBrokenGlass))
            })
    }

    /// World-side portion of ISPickupBrokenGlass / ISMoveableSpriteProps:
    /// only a unique, ordinary unsaved original floor-glass object.
    /// Reach, action timing, actual Moveable creation and hand injuries are
    /// caller responsibilities. Never use this as an independent live pickup.
    pub fn floor_glass_target(
        &self,
        coords: (i32, i32, i32),
    ) -> std::result::Result<Option<FloorGlassTarget>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let sq = st
            .get_grid_square(coords.0, coords.1, coords.2)
            .ok_or("floor glass square not resident")?;
        let mut candidates = sq
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.special && matches!(o.kind, ObjectKind::IsoBrokenGlass));
        let Some((index, obj)) = candidates.next() else {
            return Ok(None);
        };
        if candidates.next().is_some() {
            return Err("ambiguous multiple floor glass objects".into());
        }
        if !can_change_chunks(st, coords, 0) || sq.save.is_some() || obj.save.is_some() {
            return Err("persistent or save-backed floor glass pickup not ported".into());
        }
        // All existing world actions identify objects by square and index.
        // Original runtime debris is appended. Reject a removal that would
        // shift any subsequent object's identity until stable IDs are ported.
        if index + 1 != sq.objects.len() {
            return Err("floor glass removal would shift another object identity".into());
        }
        if obj
            .attached_anim_sprite
            .as_ref()
            .is_some_and(|a| !a.is_empty())
        {
            return Err("floor glass with attached objects is outside pickup scope".into());
        }
        let sm = &st.world.sprites;
        let sprite = obj.sprite.ok_or("floor glass has no sprite")?;
        let s = sm.sprite(sprite);
        let variant = (0u8..4)
            .find(|v| s.name.as_deref() == Some(format!("brokenglass_1_{v}").as_str()))
            .ok_or("not an original floor glass sprite")?;
        let p = &s.properties;
        let alias = &st.world.alias;
        // ISMoveableTools.isObjectMoveable and ISMoveableSpriteProps.new.
        if !p.has_str(alias, "IsMoveAble")
            || p.get(alias, "CustomItem") != Some("Base.BrokenGlass")
            || p.get(alias, "IsoType") != Some("IsoBrokenGlass")
            || p.get(alias, "MoveType") != Some("FloorRug")
            || p.has_str(alias, "PickUpTool")
            || s.sprite_grid.is_some()
        {
            return Err("unsupported original floor glass moveable properties".into());
        }
        if sm.named_map.get(s.name.as_deref().unwrap()) != Some(&sprite)
            || sm.get_sprite_by_id(s.id) != Some(sprite)
        {
            return Err("floor glass sprite identity is not registered".into());
        }
        // findOnSquare searches by sprite name; avoid an ambiguous sprite
        // match rather than deleting a different object.
        if sq.objects.iter().enumerate().any(|(i, o)| {
            i != index
                && (matches!(o.kind, ObjectKind::IsoBrokenGlass)
                    || o.sprite == Some(sprite)
                    || o.attached_anim_sprite
                        .as_ref()
                        .is_some_and(|a| a.contains(&sprite)))
        }) {
            return Err("ambiguous floor glass sprite on square".into());
        }
        Ok(Some(FloorGlassTarget {
            square: coords,
            object_index: index,
            variant,
            sprite_id: s.id,
            object_count: sq.objects.len(),
        }))
    }

    /// Revalidate exactly the selected object before the completion mutation.
    pub fn validate_floor_glass_pickup(
        &self,
        target: FloorGlassTarget,
    ) -> std::result::Result<(), String> {
        if self.floor_glass_target(target.square)? != Some(target) {
            return Err("stale floor glass target".into());
        }
        Ok(())
    }

    /// Already-adjacent branch of luautils.walkAdj and IsoGridSquare.canReachTo.
    /// Supports same-square and unobstructed cardinal, same-level reach.
    /// No pathfinding, diagonal reach, wall-square redirection or stair actions.
    pub fn floor_glass_pickup_context(
        &self,
        pos: Mover,
        target: FloorGlassTarget,
    ) -> std::result::Result<(), String> {
        use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
        self.validate_floor_glass_pickup(target)?;
        if !pos.x.is_finite()
            || !pos.y.is_finite()
            || !pos.z.is_finite()
            || pos.z != target.square.2 as f32
        {
            return Err("floor glass pickup requires a finite same-level position".into());
        }
        let (x, y, z) = target.square;
        let from = (pos.x.floor() as i32, pos.y.floor() as i32, z);
        let dx = x.abs_diff(from.0);
        let dy = y.abs_diff(from.1);
        let same_square = dx == 0 && dy == 0;
        if !(same_square || (dx == 1 && dy == 0) || (dx == 0 && dy == 1))
            || (x as f32 + 0.5 - pos.x).abs() > 1.6
            || (y as f32 + 0.5 - pos.y).abs() > 1.6
        {
            return Err("floor glass pickup requires same-square or cardinal adjacency within original walkAdj bounds".into());
        }
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let a = st
            .get_grid_square(from.0, from.1, z)
            .ok_or("actor square not resident")?;
        let b = st
            .get_grid_square(x, y, z)
            .ok_or("floor glass square not resident")?;
        let sm = &st.world.sprites;
        // Original getCorrectSquareForWall would redirect the target to a
        // different square. That path requires walk-to support, not this API.
        if (b.has(F::collideW) && pos.x < x as f32) || (b.has(F::collideN) && pos.y < y as f32) {
            return Err("floor glass pickup requires unsupported wall-square redirection".into());
        }
        // Conservative ordinary-world admission applies to both branches.
        // No unsupported save-backed objects, stairs/slopes or solid floors
        // obstructed by furniture. These are scope limits, not canReachTo.
        for sq in [a, b] {
            if sq.save.is_some()
                || sq
                    .objects
                    .iter()
                    .any(|o| o.save.is_some() || matches!(o.kind, ObjectKind::IsoBarricade(_)))
                || !sq.has(F::solidfloor)
                || sq.get_floor(sm).is_none()
                || sq.has_stairs()
                || sq.get_sloped_surface_direction(&st.world.alias).is_some()
                || [
                    F::solid,
                    F::solidtrans,
                    F::water,
                    F::bed,
                    F::FloorHeightOneThird,
                    F::FloorHeightTwoThirds,
                ]
                .into_iter()
                .any(|f| sq.has(f))
            {
                return Err(
                    "floor glass reach requires ordinary unobstructed floor squares".into(),
                );
            }
        }
        // IsoGridSquare.canReachTo returns true immediately when other==this.
        // No edge is crossed; walls on this square's boundaries do not block
        // picking up glass on the square the actor already occupies.
        if same_square {
            return Ok(());
        }
        // canReachTo: blocked window/door, directional wall excluding
        // DoorWallN/W and WallSE, stair-top and aggregate isWallTo checks.
        if a.is_blocked_to(b, st) {
            return Err(
                "floor glass reach blocked by original wall, door, window or stairs".into(),
            );
        }
        let north = dy == 1;
        let edge = if (north && from.1 > y) || (!north && from.0 > x) {
            a
        } else {
            b
        };
        let door_wall = if north { F::DoorWallN } else { F::DoorWallW };
        let wall = if north { F::WallN } else { F::WallW };
        if edge.objects.iter().any(|o| {
            o.sprite.is_some_and(|r| {
                let s = sm.sprite(r);
                !o.is_wall_se(sm)
                    && !s.properties.has(door_wall)
                    && ((if north { s.cut_n } else { s.cut_w }) || s.properties.has(wall))
            })
        }) {
            return Err("floor glass reach blocked by directional wall object".into());
        }
        // Conservative scope: do not reach across even open windows/frames.
        if a.is_window_to(b, st)
            || a.test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_some()
            || a.calculate_collide(&st.world.alias, Some(b), false, false, false, false, st)
        {
            return Err("floor glass reach crosses an obstructed edge".into());
        }
        Ok(())
    }

    /// Only the scene side of a completed pickup. No item reward or injury
    /// is produced here; the caller must coordinate those before using it.
    pub fn pickup_floor_glass(
        &mut self,
        target: FloorGlassTarget,
    ) -> std::result::Result<(), String> {
        self.pickup_floor_glass_unrebuilt(target)?;
        self.rebuild();
        Ok(())
    }

    pub fn pickup_floor_glass_unrebuilt(
        &mut self,
        target: FloorGlassTarget,
    ) -> std::result::Result<(), String> {
        self.validate_floor_glass_pickup(target)?;
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let (x, y, z) = target.square;
        let ci = st.chunk(x, y).ok_or("floor glass chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("floor glass square not resident")?;
        sq.remove_object(target.object_index);
        sq.recalc_properties(&st.world.sprites);
        self.touch_window_square(target.square);
        Ok(())
    }

    /// Poll after accepting the authoritative FIFO snapshot. A missing
    /// resident square or a replacement object is not acknowledgement.
    /// Like WindowTarget, this is a bounded session handle, not a globally
    /// unique object ID. Serialize actions on this square until acknowledged.
    pub fn floor_glass_pickup_observed(
        &self,
        target: FloorGlassTarget,
    ) -> std::result::Result<bool, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let sq = st
            .get_grid_square(target.square.0, target.square.1, target.square.2)
            .ok_or("floor glass square not resident")?;
        match self.floor_glass_target(target.square)? {
            Some(current) if current == target => Ok(false),
            Some(_) => Err("floor glass identity changed before acknowledgement".into()),
            None if sq.objects.len() + 1 == target.object_count
                && target.object_index == sq.objects.len()
                && !sq
                    .objects
                    .iter()
                    .any(|o| matches!(o.kind, ObjectKind::IsoBrokenGlass)) =>
            {
                Ok(true)
            }
            None => Err("floor glass square changed before acknowledgement".into()),
        }
    }

    /// An intact closed window for actual lock handling traces. In the original
    /// ordinary lock attempts struggle only from an exterior approach.
    pub fn find_locked_window_fixture(
        &self,
        perma_locked: bool,
        exterior: bool,
    ) -> Option<(Mover, IsoDirections, WindowTarget)> {
        self.find_window_fixture_matching(|t| {
            !t.open
                && !t.smashed
                && t.exterior == exterior
                && t.perma_locked == perma_locked
                && (t.locked || t.perma_locked)
                && t.barricade.is_none()
                && t.opposite_barricade.is_none()
        })
    }

    fn find_window_fixture_matching(
        &self,
        accept: impl Fn(WindowTarget) -> bool,
    ) -> Option<(Mover, IsoDirections, WindowTarget)> {
        let st = self.state.as_ref()?;
        let mut chunks: Vec<_> = st.chunks.iter().collect();
        chunks.sort_by_key(|ch| (ch.wy, ch.wx));
        let mut count = 0usize;
        let mut rejections: BTreeMap<String, (usize, String)> = BTreeMap::new();
        for ch in chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    for d in [IsoDirections::N, IsoDirections::W] {
                        let Some(index) = sq.get_window(d == IsoDirections::N) else {
                            continue;
                        };
                        count += 1;
                        let owner = (sq.x, sq.y, z);
                        let sprite = sq.objects[index]
                            .sprite
                            .and_then(|s| st.world.sprites.sprite(s).name.as_deref())
                            .unwrap_or("unnamed");
                        // Both approaches are original contextual directions;
                        // the owner may be obstructed or have another selected edge.
                        for (start, facing) in
                            [(owner, d), ((sq.x + d.dx(), sq.y + d.dy(), z), d.rot180())]
                        {
                            let pos = Mover {
                                x: start.0 as f32 + 0.5,
                                y: start.1 as f32 + 0.5,
                                z: z as f32,
                            };
                            let reason = match self.player_window_context(pos, facing) {
                                Ok(Some(target))
                                    if target.square == owner && target.object_index == index =>
                                {
                                    if accept(target) {
                                        return Some((pos, facing, target));
                                    } else {
                                        "different window state than requested".to_owned()
                                    }
                                }
                                Ok(Some(_)) => "different window selected".to_owned(),
                                Ok(None) => match checked_window(st, start, facing, owner, index) {
                                    Err(e) => e,
                                    Ok(_) => "no window selected by context".to_owned(),
                                },
                                Err(e) => e,
                            };
                            let key = reason
                                .split_once(": ")
                                .map_or(reason.as_str(), |(_, why)| why)
                                .to_owned();
                            let entry = rejections.entry(key).or_insert_with(|| {
                                (0, format!("{owner:?} {sprite} facing {}", facing.name()))
                            });
                            entry.0 += 1;
                        }
                    }
                }
            }
        }
        log::warn!("ordinary window fixture unavailable: {count} resident windows, rejection counts per approach: {rejections:?}");
        #[cfg(test)]
        eprintln!("ordinary window fixture unavailable: {count} resident windows, rejection counts per approach: {rejections:?}");
        None
    }

    /// IsoPlayer.doContextHopOverFence: checked, resident ordinary low fence.
    /// None means no candidate; Err means an apparent fence is outside scope.
    pub fn low_fence_in_direction(
        &self,
        start: (i32, i32, i32),
        dir: IsoDirections,
    ) -> std::result::Result<Option<TraversalSpan>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        low_fence_geometry(st, &st.world.alias, &st.world.sprites, start, dir)
    }

    /// zombie.characters.IsoPlayer.doContextNSWE with a dragged corpse: doContextThrowGrappledTargetOutWindow of a window
    /// before or behind the player, and doContextThrowGrappledTargetOverFence of the low fence behind. A door in front is
    /// the key's own. NOT PORTED: by the key, an empty window frame (its menu does it).
    pub fn corpse_throw_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
        seconds: f32,
    ) -> Option<zomboid_engine::zombie::lua::exposed_doors::ThrowTo> {
        use zomboid_engine::zombie::characters::player_context::context_direction_order;
        use zomboid_engine::zombie::lua::exposed_doors::ThrowTo;
        use IsoFlagType as F;
        let st = self.state.as_ref()?;
        let start = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32);
        let get = |(x, y, z): (i32, i32, i32)| st.get_grid_square(x, y, z);
        let to = |d: IsoDirections| (start.0 + d.dx(), start.1 + d.dy(), start.2);
        let order = context_direction_order(pos.x, pos.y, dir, |d| get(to(d)).is_some())?;
        let long = seconds >= 0.5;
        let sides = (order.front.iter().map(|d| (*d, false)))
            .chain(order.behind.iter().map(|d| (*d, true)));
        for (d, behind) in sides {
            match window_context_edge(st, start, d) {
                WindowContextEdge::Window { square, index } => {
                    let Ok(w) = checked_window(st, start, d, square, index) else {
                        continue;
                    };
                    let through = long || w.glass_removed || w.open && !w.smashed;
                    if through && self.window_climb_floor(w).is_ok() {
                        let north = w.north;
                        return Some(ThrowTo::Window {
                            at: square,
                            index,
                            north,
                        });
                    }
                }
                WindowContextEdge::Door { .. } => return None,
                WindowContextEdge::None if !behind && d.is_cardinal() => {
                    // isSafeToClimbOver of the side in front, as the original asks it
                    let safe = get(to(d)).is_some_and(|q| {
                        let (x, y, z) = to(d);
                        let below = get((x, y, z - 1));
                        !q.has(F::water)
                            && (q.treat_as_solid_floor(&st.world.alias)
                                || below.is_some_and(|b| b.has_stairs()))
                    });
                    let back = d.rot180();
                    let hop = match back {
                        IsoDirections::N => get(start).is_some_and(|q| q.has(F::HoppableN)),
                        IsoDirections::W => get(start).is_some_and(|q| q.has(F::HoppableW)),
                        IsoDirections::S => get(to(back)).is_some_and(|q| q.has(F::HoppableN)),
                        _ => get(to(back)).is_some_and(|q| q.has(F::HoppableW)),
                    };
                    if hop && (long || safe) && self.can_throw_over(start, to(back)) {
                        return Some(ThrowTo::Fence(back));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// zombie.iso.objects.IsoWindow.canClimbThroughHelper of the player on `start`
    fn can_throw_over(&self, start: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
        let Some(st) = self.state.as_ref() else {
            return false;
        };
        let Some(q) = st.get_grid_square(to.0, to.1, to.2) else {
            return false;
        };
        if q.has(IsoFlagType::solid) || q.has(IsoFlagType::water) {
            return false;
        }
        let side = |a: i32, b: i32| match a - b {
            0 => 0.5,
            1 => 0.3,
            _ => 0.7,
        };
        let stairs = st.get_grid_square(to.0, to.1, to.2 - 1);
        !q.treat_as_solid_floor(&st.world.alias)
            || stairs.is_some_and(|b| b.has_stairs())
            || zomboid_engine::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
                st,
                &st.world.alias,
                to.0 as f32 + side(to.0, start.0),
                to.1 as f32 + side(to.1, start.1),
                to.2 as f32,
                19,
            ) == Ok(true)
    }

    /// IsoPlayer.doContext: first supported front fence in original order.
    /// Opposite directions only query door/window/frame, never low fences.
    /// Competing unsupported contextual objects prevent admission, rather than
    /// silently choosing a fence in their place.
    pub fn player_low_fence_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
    ) -> std::result::Result<Option<TraversalSpan>, String> {
        use zomboid_engine::zombie::characters::player_context::context_direction_order;
        use IsoFlagType as F;
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if !pos.x.is_finite() || !pos.y.is_finite() || !pos.z.is_finite() || pos.z.fract() != 0.0 {
            return Ok(None);
        }
        let start = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32);
        let Some(current) = st.get_grid_square(start.0, start.1, start.2) else {
            return Ok(None);
        };
        let adjacent = |d: IsoDirections| {
            st.get_grid_square(
                start.0.wrapping_add(d.dx()),
                start.1.wrapping_add(d.dy()),
                start.2,
            )
        };
        let Some(order) = context_direction_order(pos.x, pos.y, dir, |d| adjacent(d).is_some())
        else {
            return Ok(None);
        };
        let mut chosen = None;
        for d in order.front.iter().copied() {
            let candidate = self.low_fence_in_direction(start, d)?;
            if chosen.is_none() {
                chosen = candidate;
            }
        }
        if chosen.is_none() {
            return Ok(None);
        }
        // A conservative competing-action gate. Open doors are represented by
        // their objects even when collision flags no longer describe the edge.
        let competing = |sq: &IsoGridSquare| {
            [
                F::bed,
                F::climbSheetN,
                F::climbSheetS,
                F::climbSheetW,
                F::climbSheetE,
                F::climbSheetTopN,
                F::climbSheetTopS,
                F::climbSheetTopW,
                F::climbSheetTopE,
                F::TallHoppableN,
                F::TallHoppableW,
                F::doorN,
                F::doorW,
                F::DoorWallN,
                F::DoorWallW,
                F::windowN,
                F::windowW,
                F::WindowN,
                F::WindowW,
            ]
            .into_iter()
            .any(|f| sq.has(f))
                || sq.objects.iter().any(|o| {
                    matches!(
                        o.kind,
                        ObjectKind::IsoDoor(_)
                            | ObjectKind::IsoWindow(_)
                            | ObjectKind::IsoWindowFrame { .. }
                            | ObjectKind::IsoCurtain(_)
                    ) || o
                        .save
                        .as_ref()
                        .is_some_and(|s| s.sheet_rope_health.is_some() || s.moved_thumpable)
                })
        };
        if competing(current)
            || order
                .front
                .iter()
                .chain(&order.behind)
                .copied()
                .filter_map(adjacent)
                .any(competing)
        {
            return Err("unsupported competing contextual action near low fence".into());
        }
        Ok(chosen)
    }

    /// Deterministic resident fixture search for the first admitted ordinary
    /// fence; no world streaming, mutation or fabricated geometry.
    pub fn find_low_fence_fixture(&self) -> Option<(Mover, IsoDirections, TraversalSpan)> {
        let st = self.state.as_ref()?;
        let mut chunks: Vec<_> = st.chunks.iter().collect();
        chunks.sort_by_key(|ch| (ch.wy, ch.wx));
        for ch in chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    if !sq.has(IsoFlagType::HoppableN) && !sq.has(IsoFlagType::HoppableW) {
                        continue;
                    }
                    let pos = Mover {
                        x: sq.x as f32 + 0.5,
                        y: sq.y as f32 + 0.5,
                        z: z as f32,
                    };
                    for dir in [IsoDirections::N, IsoDirections::W] {
                        if let Ok(Some(span)) = self.player_low_fence_context(pos, dir) {
                            return Some((pos, dir, span));
                        }
                    }
                }
            }
        }
        None
    }

    /// IsoPlayer.canClimbOverWall: checked resident ordinary outdoor wall.
    pub fn tall_wall_in_direction(
        &self,
        start: (i32, i32, i32),
        dir: IsoDirections,
    ) -> std::result::Result<Option<TraversalSpan>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        tall_wall_geometry(st, &st.world.alias, start, dir)
    }

    /// IsoPlayer.doContextClimbOverWall: choose the first front action in
    /// original directional order; ordinary low fences precede a tall wall.
    pub fn player_tall_wall_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
    ) -> std::result::Result<Option<TraversalSpan>, String> {
        use zomboid_engine::zombie::characters::player_context::context_direction_order;
        use IsoDirections as D;
        use IsoFlagType as F;
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if !pos.x.is_finite() || !pos.y.is_finite() || !pos.z.is_finite() || pos.z.fract() != 0.0 {
            return Ok(None);
        }
        let start = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32);
        let Some(current) = st.get_grid_square(start.0, start.1, start.2) else {
            return Ok(None);
        };
        let adjacent = |d: IsoDirections| {
            st.get_grid_square(
                start.0.wrapping_add(d.dx()),
                start.1.wrapping_add(d.dy()),
                start.2,
            )
        };
        let Some(order) = context_direction_order(pos.x, pos.y, dir, |d| adjacent(d).is_some())
        else {
            return Ok(None);
        };
        // the ropes, windows and doors in reach were asked before; of a low fence and a wall (both of priority 100) the first
        // counts
        for d in order.front.iter().copied() {
            let Some(next) = adjacent(d) else {
                continue;
            };
            if current.has(F::bed) || next.has(F::bed) {
                return Err("not ported: resting on furniture next to a tall wall".into());
            }
            let owner = if matches!(d, D::N | D::W) {
                current
            } else {
                next
            };
            if owner.has(if matches!(d, D::N | D::S) {
                F::HoppableN
            } else {
                F::HoppableW
            }) {
                return Ok(None);
            }
            if let Some(span) = self.tall_wall_in_direction(start, d)? {
                return Ok(Some(span));
            }
        }
        Ok(None)
    }

    /// Deterministic installed-map fixture search, using the same admission as live context.
    pub fn find_tall_wall_fixture(&self) -> Option<(Mover, IsoDirections, TraversalSpan)> {
        let st = self.state.as_ref()?;
        let mut chunks: Vec<_> = st.chunks.iter().collect();
        chunks.sort_by_key(|ch| (ch.wy, ch.wx));
        for ch in chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    if !sq.has_type(IsoObjectType::wall) {
                        continue;
                    }
                    for dir in [IsoDirections::N, IsoDirections::W] {
                        let pos = Mover {
                            x: sq.x as f32 + 0.5,
                            y: sq.y as f32 + 0.5,
                            z: z as f32,
                        };
                        if let Ok(Some(span)) = self.player_tall_wall_context(pos, dir) {
                            return Some((pos, dir, span));
                        }
                        let pos = Mover {
                            x: pos.x + dir.dx() as f32,
                            y: pos.y + dir.dy() as f32,
                            z: pos.z,
                        };
                        if let Ok(Some(span)) = self.player_tall_wall_context(pos, dir.rot180()) {
                            return Some((pos, dir.rot180(), span));
                        }
                    }
                }
            }
        }
        None
    }

    /// IsoGameCharacter.canClimbSheetRope / canClimbDownSheetRope: resident column geometry only.
    pub fn sheet_rope_endpoint(&self, start: (i32, i32, i32), up: bool) -> Option<(i32, i32, i32)> {
        let st = self.state.as_ref()?;
        sheet_rope_endpoint(st, &st.world.alias, start, up)
    }

    /// ClimbSheetRopeState.calculateClimb / calculateClimbOutcome: an admitted
    /// continuous column with an actual open window or ordinary fence exit.
    pub fn rope_target_from_top(
        &self,
        top: (i32, i32, i32),
    ) -> std::result::Result<Option<RopeTarget>, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let Some(sq) = st.get_grid_square(top.0, top.1, top.2) else {
            return Ok(None);
        };
        if !sheet_rope_flags(sq).1 {
            return Ok(None);
        }
        let Some(direction) = rope_direction(sq) else {
            return Ok(None);
        };
        let Some(bottom) = sheet_rope_endpoint(st, &st.world.alias, top, false) else {
            return Ok(None);
        };
        if !rope_column_valid(st, bottom, top, direction) {
            return Ok(None);
        }
        let Some(exit) = rope_edge_transition(st, top, direction, top)? else {
            return Ok(None);
        };
        Ok(Some(RopeTarget {
            bottom,
            top,
            direction,
            exit,
        }))
    }

    /// Direct descent is an explicit state/API action, not an invented E-key
    /// action: IsoPlayer.doContextClimbSheetRope only appends ascent.
    pub fn rope_direct_descent(
        &self,
        pos: Mover,
    ) -> std::result::Result<Option<RopeTarget>, String> {
        if !pos.x.is_finite() || !pos.y.is_finite() || !pos.z.is_finite() || pos.z.fract() != 0.0 {
            return Ok(None);
        }
        self.rope_target_from_top((pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32))
    }

    /// Search resident map data without generating or attaching ropes.
    pub fn find_rope_fixture(&self) -> Option<RopeTarget> {
        let st = self.state.as_ref()?;
        let mut chunks: Vec<_> = st.chunks.iter().collect();
        chunks.sort_by_key(|ch| (ch.wy, ch.wx));
        for ch in chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    if sheet_rope_flags(sq).1 {
                        if let Ok(Some(target)) = self.rope_target_from_top((sq.x, sq.y, sq.z)) {
                            return Some(target);
                        }
                    }
                }
            }
        }
        None
    }

    /// IsoPlayer.doContextClimbSheetRope / doContextWindow / doContextHopOverFence.
    /// Return the actual horizontal entry action before descending. The bool
    /// denotes ascent; a short press on an intact open window toggles it instead.
    pub fn player_rope_context(
        &self,
        pos: Mover,
        dir: IsoDirections,
        held_seconds: f32,
    ) -> std::result::Result<Option<(RopeTarget, RopeEntry, bool)>, String> {
        use zomboid_engine::zombie::characters::player_context::context_direction_order;
        use IsoDirections as D;
        use IsoFlagType as F;
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if !pos.x.is_finite()
            || !pos.y.is_finite()
            || !pos.z.is_finite()
            || pos.z.fract() != 0.0
            || !held_seconds.is_finite()
            || held_seconds < 0.0
        {
            return Ok(None);
        }
        let start = (pos.x.floor() as i32, pos.y.floor() as i32, pos.z as i32);
        let Some(current) = st.get_grid_square(start.0, start.1, start.2) else {
            return Ok(None);
        };
        let adjacent = |d: IsoDirections| {
            st.get_grid_square(
                start.0.wrapping_add(d.dx()),
                start.1.wrapping_add(d.dy()),
                start.2,
            )
        };
        let Some(order) = context_direction_order(pos.x, pos.y, dir, |d| adjacent(d).is_some())
        else {
            return Ok(None);
        };
        for (behind, dirs) in [(false, &order.front), (true, &order.behind)] {
            for d in dirs.iter().copied() {
                if !behind && directional_rope_flags(d).is_some_and(|(seg, _)| current.has(seg)) {
                    if let Some(top) = sheet_rope_endpoint(st, &st.world.alias, start, true) {
                        // A real earlier rope action is not replaced with a
                        // later door or fence if its finish branch is unsupported.
                        return match self.rope_target_from_top(top)? {
                            Some(target)
                                if target.direction == d
                                    && start.2 >= target.bottom.2
                                    && start.2 < target.top.2 =>
                            {
                                Ok(Some((target, RopeEntry::Direct, true)))
                            }
                            _ => Err("unsupported rope ascent exit or column".into()),
                        };
                    }
                }
                let edge = window_context_edge(st, start, d);
                let next = adjacent(d);
                let top = next.map(|s| (s.x, s.y, s.z));
                let valid_top = next.is_some_and(|s| sheet_rope_flags(s).1)
                    && top.is_some_and(|t| {
                        sheet_rope_endpoint(st, &st.world.alias, t, false).is_some()
                    });
                match edge {
                    WindowContextEdge::Window { .. } => {
                        if !valid_top || held_seconds < 0.5 {
                            return Ok(None);
                        }
                        let top = top.ok_or("missing rope top")?;
                        let Some(target) = self.rope_target_from_top(top)? else {
                            return Err("unsupported rope window entry".into());
                        };
                        if target.direction != d.rot180() {
                            return Err("rope entry direction differs from top exit".into());
                        }
                        if let Some(RopeTransition::Window(w)) =
                            rope_edge_transition(st, start, d, top)?
                        {
                            return Ok(Some((target, RopeEntry::Window(w), false)));
                        }
                        return Err("unsupported rope window entry".into());
                    }
                    WindowContextEdge::Door { .. } | WindowContextEdge::Other => return Ok(None),
                    WindowContextEdge::None if !behind => {
                        let Some(next) = next else {
                            continue;
                        };
                        let owner = if matches!(d, D::N | D::W) {
                            current
                        } else {
                            next
                        };
                        let hop = if matches!(d, D::N | D::S) {
                            F::HoppableN
                        } else {
                            F::HoppableW
                        };
                        if owner.has(hop) {
                            if !valid_top || held_seconds < 0.5 {
                                return Ok(None);
                            }
                            let top = top.ok_or("missing rope top")?;
                            let Some(target) = self.rope_target_from_top(top)? else {
                                return Err("unsupported rope fence entry".into());
                            };
                            if target.direction != d.rot180() {
                                return Err("rope entry direction differs from top exit".into());
                            }
                            if let Some(RopeTransition::Fence(span)) =
                                rope_edge_transition(st, start, d, top)?
                            {
                                return Ok(Some((target, RopeEntry::Fence(span), false)));
                            }
                            return Err("unsupported rope fence entry".into());
                        }
                        if owner.has(if matches!(d, D::N | D::S) {
                            F::collideN
                        } else {
                            F::collideW
                        }) && owner.has_type(IsoObjectType::wall)
                        {
                            return Ok(None);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(None)
    }

    /// Revalidate the exact top/window/fence before its horizontal animation.
    pub fn rope_transition_span(
        &self,
        target: RopeTarget,
        transition: RopeTransition,
    ) -> std::result::Result<TraversalSpan, String> {
        if self.rope_target_from_top(target.top)? != Some(target) {
            return Err("stale rope geometry".into());
        }
        let span = match transition {
            RopeTransition::Window(w) => w.span,
            RopeTransition::Fence(s) => s,
        };
        let d = match (
            span.1 .0.checked_sub(span.0 .0),
            span.1 .1.checked_sub(span.0 .1),
            span.0 .2 == span.1 .2,
        ) {
            (Some(0), Some(-1), true) => IsoDirections::N,
            (Some(0), Some(1), true) => IsoDirections::S,
            (Some(-1), Some(0), true) => IsoDirections::W,
            (Some(1), Some(0), true) => IsoDirections::E,
            _ => return Err("invalid rope transition span".into()),
        };
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if rope_edge_transition(st, span.0, d, target.top)? != Some(transition) {
            return Err("stale rope transition".into());
        }
        Ok(span)
    }

    /// ClimbSheetRopeState.execute / ClimbDownSheetRopeState.execute: apply only
    /// state-supplied vertical motion inside the admitted resident rope column.
    /// No ordinary movement/ground snap or general collision bypass is used.
    pub fn rope_move(
        &self,
        o: &mut MovingObject,
        target: RopeTarget,
        next: Mover,
    ) -> std::result::Result<(), String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        if !rope_column_valid(st, target.bottom, target.top, target.direction) {
            return Err("rope column changed or is not resident".into());
        }
        let inside = |x: f32, y: f32, z: f32| {
            x.is_finite()
                && y.is_finite()
                && z.is_finite()
                && x.floor() as i32 == target.top.0
                && y.floor() as i32 == target.top.1
                && z >= target.bottom.2 as f32
                && z <= target.top.2 as f32
        };
        if !inside(o.x, o.y, o.z) || !inside(next.x, next.y, next.z) {
            return Err("rope motion leaves admitted column".into());
        }
        let current = (target.top.0, target.top.1, next.z.floor() as i32);
        if st
            .get_grid_square(current.0, current.1, current.2)
            .is_none()
        {
            return Err("rope segment no longer resident".into());
        }
        o.last = o.current;
        o.lx = o.x;
        o.ly = o.y;
        o.x = next.x;
        o.y = next.y;
        o.z = next.z;
        o.nx = next.x;
        o.ny = next.y;
        o.current = Some(current);
        o.collided_n = false;
        o.collided_s = false;
        o.collided_w = false;
        o.collided_e = false;
        o.collided_this_frame = false;
        o.collided_door_north = None;
        Ok(())
    }

    /// zombie.iso.objects.IsoDoor.getSoundPrefix (IsoThumpable's is the same) and IsoCurtain.getSoundPrefix, of the
    /// object's closed sprite
    pub fn sound_prefix(&self, at: (i32, i32, i32), index: usize) -> Option<String> {
        use zomboid_engine::zombie::core::properties::iso_property_type::{
            CURTAIN_SOUND, DOOR_SOUND,
        };
        let st = self.state.as_ref()?;
        let of = |sprite: Option<_>, key: &str| {
            let sprite = st.world.sprites.sprite(sprite?);
            sprite.properties.get(&st.world.alias, key)
        };
        match &st
            .get_grid_square(at.0, at.1, at.2)?
            .objects
            .get(index)?
            .kind
        {
            ObjectKind::IsoCurtain(c) => Some(
                of(c.closed_sprite, CURTAIN_SOUND)
                    .map_or("CurtainShort".into(), |s| format!("Curtain{s}")),
            ),
            ObjectKind::IsoDoor(d) => {
                Some(of(d.closed_sprite, DOOR_SOUND).unwrap_or("WoodDoor").into())
            }
            ObjectKind::IsoThumpable(t) => {
                Some(of(t.closed_sprite, DOOR_SOUND).unwrap_or("WoodDoor").into())
            }
            _ => None,
        }
    }

    /// square.getRoom().getRoomDef().getArea() (None without a room)
    pub fn room_area(&self, at: (i32, i32, i32)) -> Option<f32> {
        let st = self.state.as_ref()?;
        let sq = st.get_grid_square(at.0, at.1, at.2)?;
        let grid = &st.world.meta_grid;
        let room = grid.iso_rooms.get(sq.room?)?;
        Some(grid.room(room.def).get_area() as f32)
    }

    /// zombie.characters.IsoGameCharacter.calculateBaseSpeed / calculateWalkSpeed: query the
    /// resident square and its real floor/tree. No implicit default when a square is unavailable.
    /// The first client slice uses an empty descriptor (no Park Ranger/Lumberjack bonus).
    pub fn player_terrain(&self, at: (i32, i32, i32)) -> Option<PlayerTerrain> {
        let st = self.state.as_ref()?;
        let sq = st.get_grid_square(at.0, at.1, at.2)?;
        let name = sq
            .get_floor(&st.world.sprites)
            .and_then(|i| sq.objects.get(i))
            .and_then(|o| o.sprite)
            .and_then(|r| st.world.sprites.sprite(r).name.as_deref())
            .unwrap_or("");
        let (natural_floor, sand) = player_floor_flags(name);
        let tree = sq.objects.iter().find_map(|o| match &o.kind {
            ObjectKind::IsoTree(t) => Some(t),
            _ => None,
        });
        let hedge = sq
            .properties
            .get(&st.world.alias, "Movement")
            .is_some_and(|s| {
                s.eq_ignore_ascii_case("HedgeLow") || s.eq_ignore_ascii_case("HedgeHigh")
            });
        let has_tree = sq.has_type(IsoObjectType::tree);
        let bush = sq.objects.iter().any(|o| {
            zomboid_engine::zombie::iso::worldgen::world_gen_tile::is_bush(
                o,
                &st.world.sprites,
                &st.world.alias,
            )
        });
        // IsoGameCharacter.isInTrees2: if the square's tree type is set but
        // no actual IsoTree is found, both predicates still return true.
        let in_trees = has_tree || hedge || bush;
        let in_trees_no_bush = (has_tree && tree.is_none_or(|t| t.size > 2)) || hedge;
        // IsoTree.getSlowFactor applies only with an actual tree and the
        // no-bush predicate, not to arbitrary bushes or hedge-only squares.
        let tree_slow_factor =
            tree.filter(|_| has_tree && in_trees_no_bush)
                .map(|t| match t.size {
                    1 | 2 => 0.8,
                    3 | 4 => 0.5,
                    _ => 1.0,
                });
        Some(PlayerTerrain {
            in_room: sq.room.is_some(),
            outside: sq.has(IsoFlagType::exterior),
            natural_floor,
            sand,
            tree_slow_factor,
            in_trees,
            in_trees_no_bush,
        })
    }

    /// IsoMovingObject.getGlobalMovementMod: vegetation rustles/sounds on
    /// current and 0.5-tile feeler squares, only below the half-level.
    /// delta is the original getNext()-getLast() vector at that phase.
    pub fn player_vegetation_contact(
        &self,
        pos: Mover,
        delta: [f32; 2],
    ) -> Option<VegetationContact> {
        use zomboid_engine::zombie::iso::vector2::Vector2;
        if ![pos.x, pos.y, pos.z, delta[0], delta[1]]
            .into_iter()
            .all(f32::is_finite)
        {
            return None;
        }
        let st = self.state.as_ref()?;
        let coords = (
            pos.x.floor() as i32,
            pos.y.floor() as i32,
            pos.z.floor() as i32,
        );
        let sq = st.get_grid_square(coords.0, coords.1, coords.2)?;
        if pos.z - pos.z.floor() >= 0.5 {
            return Some(VegetationContact {
                current: None,
                feeler: None,
            });
        }
        let vegetated = |sq: &IsoGridSquare| {
            sq.has_type(IsoObjectType::tree)
                || sq.objects.iter().any(|o| {
                    zomboid_engine::zombie::iso::worldgen::world_gen_tile::is_bush(
                        o,
                        &st.world.sprites,
                        &st.world.alias,
                    )
                })
        };
        let mut feeler = Vector2::new(delta[0], delta[1]);
        feeler.set_length(0.5);
        let fc = (
            (pos.x + feeler.x).floor() as i32,
            (pos.y + feeler.y).floor() as i32,
            coords.2,
        );
        Some(VegetationContact {
            current: vegetated(sq).then_some(coords),
            feeler: (fc != coords && st.get_grid_square(fc.0, fc.1, fc.2).is_some_and(vegetated))
                .then_some(fc),
        })
    }

    /// IsoGameCharacter.checkIsNearWall: resident square/adjacent properties,
    /// before the controller applies the current crouch toggle. Vehicles are
    /// not part of this controlled player slice.
    pub fn player_near_wall_sneak_bonus(
        &self,
        at: (i32, i32, i32),
    ) -> std::result::Result<f32, String> {
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let sq = st
            .get_grid_square(at.0, at.1, at.2)
            .ok_or("player square unavailable")?;
        sq.near_wall_sneak_bonus(&st.world.alias, st)
    }

    /// True when this world-space chunk has completed load/attachment and is
    /// available to collision. A queued chunk is NOT yet safe to walk into.
    /// Foreground residency only; the stream worker owns its independent mutable world.
    pub fn memory_counts(&self) -> (usize, usize, usize, usize, usize) {
        let alpha = self
            .stream_alpha
            .as_ref()
            .map_or(0, StreamAlpha::allocated_bytes);
        let Some(s) = &self.state else {
            return (0, 0, 0, 0, alpha);
        };
        let (parked, dirty, pending) = s.stream.as_ref().map_or((0, 0, 0), |w| {
            (w.parked.len(), w.dirty.len(), w.pending_save.len())
        });
        (s.chunks.len(), parked, dirty, pending, alpha)
    }
    pub fn shared_decoded_pages(&self) -> Option<SharedDecodedPages> {
        self.state
            .as_ref()?
            .stream
            .as_ref()?
            .texture_catalog
            .as_ref()?
            .shared_cache()
    }

    pub fn stream_chunk_resident(&self, wx: i32, wy: i32) -> bool {
        self.state
            .as_ref()
            .is_some_and(|st| st.chunk_index.contains_key(&(wx, wy)))
    }

    /// Detect an absent chunk along the requested move or the original Java
    /// IsoMovingObject.DoCollide half-square feeler. This is NOT a collision
    /// override: movement still waits for its real IsoGridSquare and matrices.
    /// Only valid chunks inside the active streaming window
    /// are eligible for scheduling priority.
    pub fn stream_pending_move_chunk(&self, m: &Mover, dx: f32, dy: f32) -> Option<(i32, i32)> {
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        let state = self.state.as_ref()?;
        let window = state.stream.as_ref()?.window;
        // Do not mistake a player already outside the world for a queued chunk.
        self.current_square(m.x, m.y, m.z)?;
        let len = (dx * dx + dy * dy).sqrt();
        let feeler = (m.x + dx / len * 0.5, m.y + dy / len * 0.5);
        for (x, y) in [(m.x + dx, m.y + dy), feeler] {
            let (wx, wy) = (
                (x.floor() as i32).div_euclid(8),
                (y.floor() as i32).div_euclid(8),
            );
            if window.contains(wx, wy)
                && !state.chunk_index.contains_key(&(wx, wy))
                && state.world.meta_grid.is_valid_chunk(wx, wy)
            {
                return Some((wx, wy));
            }
        }
        None
    }

    /// zombie.iso.IsoMovingObject.setCurrentSquareFromPosition: the square under a position; where there is none at
    /// that level, the first existing square below it (down to level 0).
    pub fn current_square(&self, x: f32, y: f32, z: f32) -> Option<(i32, i32, i32)> {
        let st = self.state.as_ref()?;
        let (sx, sy, sz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        if st.get_grid_square(sx, sy, sz).is_some() {
            return Some((sx, sy, sz));
        }
        (0..=sz)
            .rev()
            .find(|n| st.get_grid_square(sx, sy, *n).is_some())
            .map(|n| (sx, sy, n))
    }

    /// What `ModelInstance.PlayerData.updateLights` reads of a square besides its light: `IsoGridSquare.isOutside()` and
    /// `getRoom()` (the `IsoMetaGrid.iso_rooms` index). `None` when the square is not resident.
    pub fn square_outside_room(&self, x: i32, y: i32, z: i32) -> Option<(bool, Option<usize>)> {
        let st = self.state.as_ref()?;
        let sq = st.get_grid_square(x, y, z)?;
        Some((sq.has(IsoFlagType::exterior), sq.room))
    }

    /// IsoGameCharacter.getMinFloorZ / getHeightAboveFloor, with resident
    /// square membership resolved as IsoMovingObject.findCurrentGridSquare.
    /// Geometry only: caller owns climbing exclusions, time integration,
    /// landing severity and animation. Missing resident data is an error,
    /// never the original's synthetic one-level fallback.
    pub fn player_floor_sample(&self, pos: Mover) -> std::result::Result<FloorSample, String> {
        if ![pos.x, pos.y, pos.z].into_iter().all(f32::is_finite) {
            return Err("non-finite floor sample position".into());
        }
        let st = self.state.as_ref().ok_or("player world unavailable")?;
        let (x, y, z) = (
            pos.x.floor() as i32,
            pos.y.floor() as i32,
            pos.z.floor() as i32,
        );
        let ci = st.chunk(x, y).ok_or("floor sample chunk not resident")?;
        let chunk = &st.chunks[ci];
        let min = chunk.get_min_level();
        // Limit the search to resident levels; never turn a missing column
        // into a ground plane. findCurrentGridSquare searches towards zero.
        let current = if z >= 0 {
            (0.max(min)..=z.min(chunk.get_max_level()))
                .rev()
                .find_map(|level| st.get_grid_square(x, y, level))
        } else {
            (z.max(min)..=0.min(chunk.get_max_level()))
                .find_map(|level| st.get_grid_square(x, y, level))
        }
        .ok_or("no resident current square for floor sample")?;
        let coords = (current.x, current.y, current.z);
        let (dx, dy) = (pos.x - pos.x.floor(), pos.y - pos.y.floor());
        let apparent =
            |sq: &IsoGridSquare| sq.get_apparent_z(&st.world.alias, dx, dy, FBO_RENDER_CHUNK);
        let sample = |sq: &IsoGridSquare, floor_z: f32, surface: FloorSurface| FloorSample {
            square: coords,
            floor_square: (sq.x, sq.y, sq.z),
            floor_z,
            height_above_floor: pos.z - floor_z,
            min_floor_z: min,
            surface,
        };
        if current.has_stairs() {
            let a = apparent(current);
            if pos.z >= a {
                return Ok(sample(current, a, FloorSurface::Stairs));
            }
        }
        if current
            .get_sloped_surface_direction(&st.world.alias)
            .is_some()
        {
            let a = apparent(current);
            if pos.z >= a {
                return Ok(sample(current, a, FloorSurface::Slope));
            }
        }
        if current.treat_as_solid_floor(&st.world.alias) {
            return Ok(sample(current, current.z as f32, FloorSurface::SolidFloor));
        }
        if current.z == min {
            return Ok(sample(
                current,
                current.z as f32,
                FloorSurface::ChunkMinimum,
            ));
        }
        for level in (min..=current.z).rev() {
            let Some(sq) = st.get_grid_square(x, y, level) else {
                continue;
            };
            if sq.has_stairs() {
                return Ok(sample(sq, apparent(sq), FloorSurface::Stairs));
            }
            if sq.get_sloped_surface_direction(&st.world.alias).is_some() {
                return Ok(sample(sq, apparent(sq), FloorSurface::Slope));
            }
            if sq.treat_as_solid_floor(&st.world.alias) {
                return Ok(sample(sq, sq.z as f32, FloorSurface::SolidFloor));
            }
        }
        Err("resident column has no original floor surface; fallback height is unsupported".into())
    }

    /// Deterministically locate a real, resident ordinary floor edge that
    /// the existing horizontal collision mover can cross into an air square
    /// above a genuine lower solid floor. Do not modify geometry or manufacture
    /// a landing. Returned endpoint retains the original height.
    pub fn find_fall_fixture(&self) -> Option<(Mover, IsoDirections, Mover, FloorSample)> {
        let st = self.state.as_ref()?;
        let mut chunks: Vec<_> = st.chunks.iter().collect();
        chunks.sort_by_key(|c| (c.wy, c.wx));
        let safe = |sq: &IsoGridSquare| {
            !sq.has_stairs()
                && sq.get_sloped_surface_direction(&st.world.alias).is_none()
                && ![
                    IsoFlagType::solid,
                    IsoFlagType::solidtrans,
                    IsoFlagType::water,
                    IsoFlagType::bed,
                    IsoFlagType::FloorHeightOneThird,
                    IsoFlagType::FloorHeightTwoThirds,
                ]
                .into_iter()
                .any(|f| sq.has(f))
        };
        for ch in chunks {
            for z in ch.get_min_level().saturating_add(1)..=ch.get_max_level() {
                for i in 0..64 {
                    let Some(a) = ch.get_grid_square(i % 8, i / 8, z) else {
                        continue;
                    };
                    if !safe(a)
                        || !a.has(IsoFlagType::solidfloor)
                        || a.get_floor(&st.world.sprites).is_none()
                    {
                        continue;
                    }
                    let start = Mover {
                        x: a.x as f32 + 0.5,
                        y: a.y as f32 + 0.5,
                        z: z as f32,
                    };
                    for dir in [
                        IsoDirections::N,
                        IsoDirections::W,
                        IsoDirections::S,
                        IsoDirections::E,
                    ] {
                        let (x, y) = (a.x + dir.dx(), a.y + dir.dy());
                        let Some(b) = st.get_grid_square(x, y, z) else {
                            continue;
                        };
                        if !safe(b)
                            || b.treat_as_solid_floor(&st.world.alias)
                            || a.is_blocked_to(b, st)
                            || a.is_window_to(b, st)
                            || self.test_collide_adjacent((a.x, a.y, z), dir.dx(), dir.dy(), 0)
                        {
                            continue;
                        }
                        let dest = Mover {
                            x: x as f32 + 0.5,
                            y: y as f32 + 0.5,
                            z: z as f32,
                        };
                        let Ok(sample) = self.player_floor_sample(dest) else {
                            continue;
                        };
                        if sample.surface != FloorSurface::SolidFloor
                            || sample.height_above_floor < 1.0
                        {
                            continue;
                        }
                        let Some(landing) = st.get_grid_square(
                            sample.floor_square.0,
                            sample.floor_square.1,
                            sample.floor_square.2,
                        ) else {
                            continue;
                        };
                        if !safe(landing) || landing.get_floor(&st.world.sprites).is_none() {
                            continue;
                        }
                        // Verify the real mover's small horizontal steps
                        // reach the unsupported column without an artificial
                        // traversal exception or unexpected stair snap.
                        let mut m = start;
                        for _ in 0..10 {
                            self.move_character(
                                &mut m,
                                dir.dx() as f32 * 0.1,
                                dir.dy() as f32 * 0.1,
                            );
                        }
                        if m.x.floor() as i32 == x && m.y.floor() as i32 == y && m.z == start.z {
                            return Some((start, dir, m, sample));
                        }
                    }
                }
            }
        }
        None
    }

    /// zombie.iso.IsoMovingObject.doStairs for a character that moved from square `last` to position `m`: sets the
    /// height from the staircase under the character, snaps to the whole level when a top stair was just left, and
    /// keeps the character off the open side of a stairwell. Compared with the original through MoverProbe (a character moved by hand over
    /// a north and a west staircase, up and down: positions, heights and squares identical). Climbing states are not modelled.
    pub fn do_stairs(&self, last: (i32, i32, i32), m: &mut Mover) {
        self.do_stairs_for(last, m, true)
    }

    /// `do_stairs` for a character (`is_character`: the height snaps to the whole level after a top stair) or for
    /// another moving object.
    pub fn do_stairs_for(&self, last: (i32, i32, i32), m: &mut Mover, is_character: bool) {
        let current = self.current_square(m.x, m.y, m.z);
        self.do_stairs_at(last, current, m, is_character)
    }

    /// `doStairs` with the object's current square given (the original uses the square set before the move).
    pub fn do_stairs_at(
        &self,
        last: (i32, i32, i32),
        current: Option<(i32, i32, i32)>,
        m: &mut Mover,
        is_character: bool,
    ) {
        let Some(st) = self.state.as_ref() else {
            return;
        };
        let sq = |x: i32, y: i32, z: i32| st.get_grid_square(x, y, z);
        let Some(last_sq) = sq(last.0, last.1, last.2) else {
            return;
        };
        let Some(c) = current else {
            return;
        };
        let Some(mut current) = sq(c.0, c.1, c.2) else {
            return;
        };
        use IsoObjectType::{stairsTN, stairsTW};
        let top = |s: &IsoGridSquare| s.has_type(stairsTN) || s.has_type(stairsTW);
        if top(current) && m.z - m.z.floor() < 0.1 {
            if let Some(below) = sq(current.x, current.y, current.z - 1).filter(|b| top(b)) {
                current = below;
            }
        }
        if is_character && top(last_sq) {
            // java.lang.Math.round(float)
            m.z = (m.z + 0.5).floor();
        }
        let mut z = m.z;
        if current.has_stairs() {
            z = current.get_apparent_z(
                &st.world.alias,
                m.x - current.x as f32,
                m.y - current.y as f32,
                FBO_RENDER_CHUNK,
            );
        }
        let frac = |v: f32| v - v.floor();
        let has = |s: Option<&IsoGridSquare>, t: IsoObjectType| s.is_some_and(|s| s.has_type(t));
        let up = sq(last_sq.x, last_sq.y, last_sq.z + 1);
        if last_sq.has_type(stairsTN) && up.is_some_and(|u| u.has(IsoFlagType::WallN)) {
            if frac(m.x) > 0.8 && !has(sq(last_sq.x + 1, last_sq.y, last_sq.z), stairsTN) {
                m.x = m.x.floor() + 0.8;
            }
            if !current.has_stairs() {
                m.y = (m.y + 0.5).floor();
            }
        }
        if last_sq.has_type(stairsTW) && up.is_some_and(|u| u.has(IsoFlagType::WallW)) {
            if frac(m.y) > 0.8 && !has(sq(last_sq.x, last_sq.y + 1, last_sq.z), stairsTW) {
                m.y = m.y.floor() + 0.8;
            }
            if !current.has_stairs() {
                m.x = (m.x + 0.5).floor();
            }
        }
        let down = sq(current.x, current.y, current.z - 1);
        if current.has(IsoFlagType::WallN) && has(down, stairsTN) {
            if frac(m.x) > 0.8 && !has(sq(current.x + 1, current.y, current.z - 1), stairsTN) {
                m.x = m.x.floor() + 0.8;
            }
            if frac(m.x) < 0.2 && !has(sq(current.x - 1, current.y, current.z - 1), stairsTN) {
                m.x = m.x.floor() + 0.2;
            }
        }
        if current.has(IsoFlagType::WallW) && has(down, stairsTW) {
            if frac(m.y) > 0.8 && !has(sq(current.x, current.y + 1, current.z - 1), stairsTW) {
                m.y = m.y.floor() + 0.8;
            }
            if frac(m.y) < 0.2 && !has(sq(current.x, current.y - 1, current.z - 1), stairsTW) {
                m.y = m.y.floor() + 0.2;
            }
        }
        if (z - m.z).abs() < 0.95 {
            m.z = z;
        }
    }

    /// One tick of a character wanting to move by (dx, dy) squares: the original's movement resolution for moving
    /// objects (`postupdate`: collision with walls, doors and windows, sliding along the free axis, 3/4 speed on
    /// stairs), with the character rule of `doStairs` (the height snaps to the level after a top stair). The
    /// original additionally pushes characters out of walls with its polygon collision (`PolygonalMap2`), which is
    /// not ported, so a character can stand closer to a wall here.
    pub fn move_character(&self, m: &mut Mover, dx: f32, dy: f32) -> bool {
        let mut o = MovingObject::new(m.x, m.y, m.z, self.current_square(m.x, m.y, m.z));
        o.nx = m.x + dx;
        o.ny = m.y + dy;
        self.postupdate_for(&mut o, true);
        let moved = o.x != m.x || o.y != m.y;
        *m = Mover {
            x: o.x,
            y: o.y,
            z: o.z,
        };
        moved
    }
}

/// zombie.iso.IsoMovingObject: the movement state of an object that is not a character (no polygon collision, no
/// states): position, the position it wants to reach this tick, and what it collided with.
#[derive(Clone, Debug, PartialEq)]
pub struct MovingObject {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// `nx`, `ny`: where the object tries to be at the end of the tick.
    pub nx: f32,
    pub ny: f32,
    /// `lx`, `ly`: position at the start of the tick.
    pub lx: f32,
    pub ly: f32,
    pub current: Option<(i32, i32, i32)>,
    pub last: Option<(i32, i32, i32)>,
    pub alt_collide: bool,
    pub collided_n: bool,
    pub collided_s: bool,
    pub collided_w: bool,
    pub collided_e: bool,
    pub collided_this_frame: bool,
    /// Actual collided IsoDoor from the static special-object query.
    pub collided_door_north: Option<bool>,
}

impl MovingObject {
    pub fn new(x: f32, y: f32, z: f32, current: Option<(i32, i32, i32)>) -> Self {
        MovingObject {
            x,
            y,
            z,
            nx: x,
            ny: y,
            lx: x,
            ly: y,
            current,
            last: None,
            alt_collide: false,
            collided_n: false,
            collided_s: false,
            collided_w: false,
            collided_e: false,
            collided_this_frame: false,
            collided_door_north: None,
        }
    }
}

impl Scene {
    /// zombie.iso.IsoGridSquare.testCollideAdjacent for an object that is not a player: doors, windows and window
    /// frames first, then the square's collide matrix.
    pub fn test_collide_adjacent(&self, from: (i32, i32, i32), x: i32, y: i32, z: i32) -> bool {
        let Some(st) = self.state.as_ref() else {
            return true;
        };
        let Some(matrix) = self.collision.collide_matrix(from.0, from.1, from.2) else {
            return true;
        };
        if matrix == -1
            || !(-1..=1).contains(&x)
            || !(-1..=1).contains(&y)
            || !(-1..=1).contains(&z)
        {
            return true;
        }
        if let (Some(a), Some(b)) = (
            st.get_grid_square(from.0, from.1, from.2),
            st.get_grid_square(from.0 + x, from.1 + y, from.2 + z),
        ) {
            if a.test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_some()
            {
                return true;
            }
        }
        (matrix >> ((x + 1) + (y + 1) * 3 + (z + 1) * 9)) & 1 == 1
    }

    /// Capture the actual blocking special object chosen by the existing
    /// testCollideAdjacent path. Do not classify generic solids as doors.
    fn collision_door_north(&self, from: (i32, i32, i32), to: (i32, i32, i32)) -> Option<bool> {
        let st = self.state.as_ref()?;
        let a = st.get_grid_square(from.0, from.1, from.2)?;
        let b = st.get_grid_square(to.0, to.1, to.2)?;
        let matrix = self.collision.collide_matrix(from.0, from.1, from.2)?;
        if matrix == -1 {
            return None;
        }
        let (x, y, z, index) =
            a.test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)?;
        let object = st.get_grid_square(x, y, z)?.objects.get(index)?;
        match &object.kind {
            ObjectKind::IsoDoor(d) => Some(d.north),
            ObjectKind::IsoThumpable(d) if d.is_door => Some(d.north),
            _ => None,
        }
    }

    /// IsoMovingObject.checkHitWall and IsoGridSquare.getWallType.
    /// Use the square at checkHitWall (before the final stairs/height step).
    /// Safe ordinary vault candidates are excluded from wall impacts;
    /// automatic vault geometry is available through player_auto_vault_span.
    pub fn player_wall_contact(
        &self,
        o: &MovingObject,
        dir: IsoDirections,
    ) -> zomboid_engine::zombie::characters::player_collision::WallContact {
        use zomboid_engine::zombie::characters::player_collision::WallContact;
        use IsoFlagType as F;
        let mut c = WallContact {
            north: o.collided_n,
            south: o.collided_s,
            west: o.collided_w,
            east: o.collided_e,
            door_north: o.collided_door_north,
            ..Default::default()
        };
        if !c.any() {
            return c;
        }
        let Some(at) = o.last.or(o.current) else {
            return c;
        };
        let Some(st) = self.state.as_ref() else {
            return c;
        };
        let Some(sq) = st.get_grid_square(at.0, at.1, at.2) else {
            return c;
        };
        let has_n = |sq: &IsoGridSquare| sq.has(F::WallN) || sq.has(F::WallNW);
        let has_w = |sq: &IsoGridSquare| sq.has(F::WallW) || sq.has(F::WallNW);
        if has_n(sq) {
            c.wall_type |= 1;
        }
        if has_w(sq) {
            c.wall_type |= 4;
        }
        if st.get_grid_square(at.0, at.1 + 1, at.2).is_some_and(has_n) {
            c.wall_type |= 2;
        }
        if st.get_grid_square(at.0 + 1, at.1, at.2).is_some_and(has_w) {
            c.wall_type |= 8;
        }
        c.vault_over = self.player_auto_vault_span(o, dir).is_some();
        c
    }

    /// zombie.iso.IsoMovingObject.checkVaultOver and IsoGridSquare.isPlayerAbleToHopWallTo:
    /// actual contacted low fence, restricted to the ordinary flat-floor slice.
    /// Running/sprinting and state gates belong to the caller.
    pub fn player_auto_vault_span(
        &self,
        o: &MovingObject,
        dir: IsoDirections,
    ) -> Option<TraversalSpan> {
        use IsoDirections as D;
        use IsoFlagType as F;
        let at = o.last.or(o.current)?;
        let st = self.state.as_ref()?;
        let current = st.get_grid_square(at.0, at.1, at.2)?;
        // N/W use the current square as feeler; S/E use the adjacent square.
        // Java isAdjacentTo explicitly accepts the same square.
        if dir == D::SE
            && st
                .get_grid_square(at.0 + 1, at.1 + 1, at.2)
                .is_some_and(|s| s.has(F::HoppableN) && s.has(F::HoppableW))
        {
            return None;
        }
        let d = if o.collided_n && !o.collided_w && !o.collided_e && dir.dy() == -1 {
            D::N
        } else if o.collided_s && !o.collided_w && !o.collided_e && dir.dy() == 1 {
            D::S
        } else if o.collided_w && !o.collided_n && !o.collided_s && dir.dx() == -1 {
            D::W
        } else if o.collided_e && !o.collided_n && !o.collided_s && dir.dx() == 1 {
            D::E
        } else {
            return None;
        };
        let span = self.low_fence_in_direction(at, d).ok().flatten()?;
        let feeler = if matches!(d, D::S | D::E) {
            st.get_grid_square(span.1 .0, span.1 .1, span.1 .2)?
        } else {
            current
        };
        // The supported low fence geometry already excludes stairs. Retain
        // the explicit original non-hoppable-wall object predicate here.
        let north = matches!(d, D::N | D::S);
        let owner = if matches!(d, D::N | D::W) {
            current
        } else {
            feeler
        };
        if owner.objects.iter().any(|obj| {
            let Some(s) = obj.sprite else {
                return false;
            };
            if obj.is_wall_se(&st.world.sprites) {
                return false;
            }
            if matches!(&obj.kind,ObjectKind::IsoWindow(w) if w.north==north) {
                return true;
            }
            let sprite = st.world.sprites.sprite(s);
            let p = &sprite.properties;
            let (cut, wall, trans_flag, hop, tall) = if north {
                (
                    sprite.cut_n,
                    F::WallN,
                    F::WallNTrans,
                    F::HoppableN,
                    F::TallHoppableN,
                )
            } else {
                (
                    sprite.cut_w,
                    F::WallW,
                    F::WallWTrans,
                    F::HoppableW,
                    F::TallHoppableW,
                )
            };
            (cut || p.has(wall) || p.has(trans_flag)) && !p.has(hop) && !p.has(tall)
        }) {
            return None;
        }
        Some(span)
    }

    /// zombie.iso.IsoMovingObject.findCurrentGridSquare: the square at the position, searching towards level 0.
    fn find_current_grid_square(&self, x: f32, y: f32, z: f32) -> Option<(i32, i32, i32)> {
        let st = self.state.as_ref()?;
        let (xi, yi, mut zi) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
        let sign = zi.signum();
        loop {
            if st.get_grid_square(xi, yi, zi).is_some() {
                return Some((xi, yi, zi));
            }
            zi -= sign;
            if zi == -sign {
                return None;
            }
        }
    }

    /// zombie.iso.IsoMovingObject.DoCollide: does the step to (nx, ny) cross into a blocked square, or does the
    /// "feeler" half a square ahead touch one? Sets the collided-direction flags; `favour` 1 keeps the north/south
    /// flags of a diagonal hit, 2 keeps east/west.
    fn do_collide(
        &self,
        o: &mut MovingObject,
        favour: i32,
        traversal: Option<TraversalSpan>,
        counter: bool,
    ) -> bool {
        let Some(st) = self.state.as_ref() else {
            return false;
        };
        // setCurrentSquareFromPosition(nx, ny) with the object's height
        o.current = self.current_square(o.nx, o.ny, o.z);
        if o.current.is_none() {
            if o.nx != o.lx || o.ny != o.ly {
                // Walking off the loaded world: stay where the tick started.
                o.collided_w |= o.nx < o.lx;
                o.collided_e |= o.nx > o.lx;
                o.collided_n |= o.ny < o.ly;
                o.collided_s |= o.ny > o.ly;
                o.nx = o.lx;
                o.ny = o.ly;
                o.current = o.last;
                o.collided_this_frame = true;
                return true;
            }
            return false;
        }
        let favour_flags = |o: &mut MovingObject| {
            if (o.collided_s || o.collided_n) && (o.collided_e || o.collided_w) {
                if favour == 2 {
                    o.collided_s = false;
                    o.collided_n = false;
                } else if favour == 1 {
                    o.collided_w = false;
                    o.collided_e = false;
                }
            }
        };
        if let (Some(cur), Some(last)) = (o.current, o.last) {
            if cur != last {
                if traversal.is_some_and(|span| {
                    if counter {
                        counter_span_contains(span, last, cur)
                    } else {
                        traversal_ignores_collision(span, last, cur)
                    }
                }) {
                    return false;
                }
                if self.test_collide_adjacent(last, cur.0 - last.0, cur.1 - last.1, cur.2 - last.2)
                {
                    if let Some(north) = self.collision_door_north(last, cur) {
                        o.collided_door_north = Some(north);
                    }
                    o.collided_e |= last.0 < cur.0;
                    o.collided_w |= last.0 > cur.0;
                    o.collided_s |= last.1 < cur.1;
                    o.collided_n |= last.1 > cur.1;
                    o.current = Some(last);
                    favour_flags(o);
                    o.collided_this_frame = true;
                    return true;
                }
                return false;
            }
        }
        if o.nx != o.lx || o.ny != o.ly {
            // getFeelerTile(feelersize = 0.5): Vector2.setLength normalises unless the length is already 1.
            let (mut vx, mut vy) = (o.nx - o.lx, o.ny - o.ly);
            let len_sq = vx * vx + vy * vy;
            if (1.0 - len_sq).abs() >= 1.0e-5 {
                if len_sq == 0.0 {
                    vx = 0.0;
                    vy = 0.0;
                } else {
                    let len = (len_sq as f64).sqrt() as f32;
                    vx /= len;
                    vy /= len;
                }
            }
            let feeler = Some((
                (o.x + vx * 0.5).floor() as i32,
                (o.y + vy * 0.5).floor() as i32,
                o.z.floor() as i32,
            ))
            .filter(|f| st.get_grid_square(f.0, f.1, f.2).is_some());
            if let (Some(f), Some(cur)) = (feeler, o.current) {
                if f != cur
                    && !traversal.is_some_and(|span| {
                        if counter {
                            counter_span_contains(span, cur, f)
                        } else {
                            traversal_ignores_collision(span, cur, f)
                        }
                    })
                    && self.test_collide_adjacent(cur, f.0 - cur.0, f.1 - cur.1, f.2 - cur.2)
                {
                    if let Some(north) = self.collision_door_north(cur, f) {
                        o.collided_door_north = Some(north);
                    }
                    if o.last.is_some() {
                        o.collided_e |= cur.0 < f.0;
                        o.collided_w |= cur.0 > f.0;
                        o.collided_s |= cur.1 < f.1;
                        o.collided_n |= cur.1 > f.1;
                        favour_flags(o);
                    }
                    o.collided_this_frame = true;
                    return true;
                }
            }
        }
        false
    }

    /// zombie.iso.IsoMovingObject.postupdate for an object that is not a character: resolves the wanted step
    /// (`nx`, `ny`) against walls, doors and windows, sliding along the axis that is free, slows down on stairs,
    /// then follows stairs. The caller sets `lx`/`ly` (as `update` does) and `nx`/`ny` before each call.
    pub fn postupdate(&self, o: &mut MovingObject) {
        self.postupdate_for(o, false)
    }

    /// `postupdate` with the character variants of `doStairs` and of the height snap (which a character skips).
    pub fn postupdate_for(&self, o: &mut MovingObject, is_character: bool) {
        self.postupdate_with_traversal(o, is_character, None)
    }

    /// The caller supplies a checked active traversal state, otherwise None.
    /// Missing resident squares are still rejected by the ordinary mover.
    pub fn postupdate_with_traversal(
        &self,
        o: &mut MovingObject,
        is_character: bool,
        traversal: Option<TraversalSpan>,
    ) {
        let counter = is_character && traversal.is_some_and(|s| self.validated_counter_span(s));
        if o.current.is_none() {
            // ensureOnTile does nothing for a non-player without a square; the rest still runs.
        }
        o.collided_this_frame = false;
        o.collided_door_north = None;
        o.collided_n = false;
        o.collided_s = false;
        o.collided_w = false;
        o.collided_e = false;
        o.last = o.current;
        let (tx, ty) = (o.nx - o.x, o.ny - o.y);
        let tl = ((tx * tx + ty * ty) as f64).sqrt() as f32;
        if tl > 1.0 {
            o.nx = o.x + tx / tl;
            o.ny = o.y + ty / tl;
        }
        // PolygonalMap2.resolveCollision: a character on foot along the vehicles
        if let Some(st) = self
            .state
            .as_ref()
            .filter(|_| is_character && traversal.is_none())
        {
            (o.nx, o.ny) = st.vehicle_collision((o.x, o.y, o.z), o.current, (o.nx, o.ny));
        }
        let (onx, ony) = (o.nx, o.ny);
        let pass = |s: &Scene, o: &mut MovingObject, first: i32, second: i32| -> bool {
            let mut did = false;
            s.do_collide(o, first, traversal, counter);
            if o.collided_n || o.collided_s {
                o.ny = o.ly;
            }
            if o.collided_w || o.collided_e {
                o.nx = o.lx;
            }
            s.do_collide(o, second, traversal, counter);
            if o.collided_n || o.collided_s {
                o.ny = o.ly;
                did = true;
            }
            if o.collided_w || o.collided_e {
                o.nx = o.lx;
                did = true;
            }
            did
        };
        let (a, b) = if o.alt_collide { (2, 1) } else { (1, 2) };
        let did = pass(self, o, a, b);
        o.alt_collide = !o.alt_collide;
        let len = (o.nx - o.lx).abs() + (o.ny - o.ly).abs();
        let (lnx, lny) = (o.nx, o.ny);
        o.nx = onx;
        o.ny = ony;
        if did {
            let (a, b) = if o.alt_collide { (2, 1) } else { (1, 2) };
            pass(self, o, a, b);
            if (o.nx - o.lx).abs() + (o.ny - o.ly).abs() < len {
                o.nx = lnx;
                o.ny = lny;
            }
        }
        if o.collided_this_frame {
            o.current = o.last;
        }
        let (mut dx, mut dy) = (o.nx - o.x, o.ny - o.y);
        // getGlobalMovementMod: three quarters of the speed on stairs.
        let on_stairs = o
            .current
            .and_then(|c| {
                self.state
                    .as_ref()
                    .and_then(|st| st.get_grid_square(c.0, c.1, c.2))
            })
            .is_some_and(|s| s.has_stairs());
        let movement_mod = if dx.abs() > 0.0 || dy.abs() > 0.0 {
            if on_stairs {
                0.75
            } else {
                1.0
            }
        } else {
            0.0
        };
        if dx.abs() > 0.01 || dy.abs() > 0.01 {
            dx *= movement_mod;
            dy *= movement_mod;
        }
        o.x += dx;
        o.y += dy;
        o.nx = o.x;
        o.ny = o.y;
        // doStairs uses the square set during collision and the previous one; handleSlopedSurface is not ported.
        if let (Some(_), Some(last)) = (o.current, o.last) {
            let mut m = Mover {
                x: o.x,
                y: o.y,
                z: o.z,
            };
            self.do_stairs_at(last, o.current, &mut m, is_character);
            o.x = m.x;
            o.y = m.y;
            o.z = m.z;
            o.nx = o.x;
            o.ny = o.y;
        }
        o.current = self.find_current_grid_square(o.x, o.y, o.z);
        // snapZToCurrentSquare
        if let Some(c) = o.current.filter(|_| !is_character) {
            o.z = o.z.min(c.2 as f32 + 0.99999);
        }
        if o.current.is_none() {
            if let Some(last) = o.last {
                o.current = Some(last);
                o.x = last.0 as f32 + 0.5;
                o.y = last.1 as f32 + 0.5;
                o.nx = o.x;
                o.ny = o.y;
                o.z = o.z.min(last.2 as f32 + 0.99999);
            }
        }
    }
}

/// `PerformanceSettings.fboRenderChunk`: true in the original's default settings; it shifts stair heights by 0.1.
const FBO_RENDER_CHUNK: bool = true;

impl Scene {
    /// zombie.CombatManager.calcHitListShove: resident, ordinary unobstructed
    /// standing-target subset. Window, transparent wall and barricade branches
    /// are deliberately excluded until their complete attack checks are ported.
    pub fn ordinary_shove_path(&self, from: Mover, to: Mover) -> bool {
        if ![from.x, from.y, from.z, to.x, to.y, to.z]
            .into_iter()
            .all(f32::is_finite)
        {
            return false;
        }
        let a = (
            from.x.floor() as i32,
            from.y.floor() as i32,
            from.z.floor() as i32,
        );
        let b = (
            to.x.floor() as i32,
            to.y.floor() as i32,
            to.z.floor() as i32,
        );
        if a.2 != b.2 || a.0.abs_diff(b.0) > 1 || a.1.abs_diff(b.1) > 1 {
            return false;
        }
        let Some(st) = &self.state else {
            return false;
        };
        let (Some(sa), Some(sb)) = (
            st.get_grid_square(a.0, a.1, a.2),
            st.get_grid_square(b.0, b.1, b.2),
        ) else {
            return false;
        };
        if sa.has_stairs() || sb.has_stairs() {
            return false;
        }
        if a == b {
            return true;
        }
        // Check both cardinal routes for a diagonal to avoid unsupported
        // corner, wall/window and missing-intermediate-square cases.
        let clear_edge = |s: &IsoGridSquare, t: &IsoGridSquare| {
            !s.is_wall_to(t, st)
                && !s.is_window_to(t, st)
                && !s.is_blocked_to(t, st)
                && !t.is_blocked_to(s, st)
                && ![s, t].into_iter().any(|sq| {
                    sq.objects
                        .iter()
                        .any(|o| matches!(o.kind, ObjectKind::IsoBarricade(_)))
                })
        };
        if a.0 != b.0 && a.1 != b.1 {
            let (Some(sx), Some(sy)) = (
                st.get_grid_square(b.0, a.1, a.2),
                st.get_grid_square(a.0, b.1, a.2),
            ) else {
                return false;
            };
            if !clear_edge(sa, sx)
                || !clear_edge(sa, sy)
                || !clear_edge(sx, sb)
                || !clear_edge(sy, sb)
            {
                return false;
            }
        } else if !clear_edge(sa, sb) {
            return false;
        }
        matches!(
            line_clear(
                &st.world.sprites,
                &st.world.alias,
                st,
                a.0,
                a.1,
                a.2,
                b.0,
                b.1,
                b.2,
                false,
                10000,
                false
            ),
            TestResults::Clear | TestResults::ClearThroughOpenDoor
        )
    }

    /// Conservative firearm visibility slice, on one level or between two. Closed doors,
    /// windows and other through-object outcomes need their original impact path.
    pub fn ordinary_firearm_path(&self, from: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
        let Some(st) = &self.state else {
            return false;
        };
        if st.get_grid_square(from.0, from.1, from.2).is_none()
            || st.get_grid_square(to.0, to.1, to.2).is_none()
        {
            return false;
        }
        matches!(
            line_clear(
                &st.world.sprites,
                &st.world.alias,
                st,
                from.0,
                from.1,
                from.2,
                to.0,
                to.1,
                to.2,
                false,
                10000,
                false
            ),
            TestResults::Clear | TestResults::ClearThroughOpenDoor
        )
    }

    /// zombie.iso.LosUtil.lineClear between two squares of one level, as a client computes it; a closed window or
    /// door in the way counts as seen through only where the original says so. `false` without engine state.
    pub fn line_clear(&self, from: (i32, i32), to: (i32, i32), z: i32) -> bool {
        let Some(st) = &self.state else { return false };
        line_clear(
            &st.world.sprites,
            &st.world.alias,
            st,
            from.0,
            from.1,
            z,
            to.0,
            to.1,
            z,
            false,
            10000,
            false,
        ) != TestResults::Blocked
    }

    /// Recompute instances and collision from the engine squares (after an object changed).
    pub fn rebuild(&mut self) {
        self.invalidate_all_fbo_chunks();
        self.presentations.clear();
        self.presentation_bands = PresentationBands::default();
        let Some(mut state) = self.state.take() else {
            return;
        };
        let pending;
        {
            let SceneState {
                world,
                chunks,
                bounds,
                levels,
                missing,
                ..
            } = &state;
            let (x0, y0, x1, y1) = *bounds;
            let (zmin, zmax) = *levels;
            let missing = *missing;
            let atlas = &self.atlas;
            let mut matrices: Vec<(i32, i32, i32, i32, i32, i32)> = Vec::new();

            let mut collision = Collision::default();
            {
                let mut grid = RegionGrid(std::collections::HashMap::new());
                for ch in chunks.iter() {
                    for z in ch.get_min_level()..=ch.get_max_level() {
                        for i in 0..64 {
                            if let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) {
                                grid.0.insert((sq.x, sq.y, sq.z), sq);
                            }
                        }
                    }
                }
                for sq in grid.0.values() {
                    let (c, path, vision) = sq.calculate_matrices(&world.alias, &grid);
                    collision.set_collide_matrix(sq.x, sq.y, sq.z, c);
                    matrices.push((sq.x, sq.y, sq.z, c, path, vision));
                    let mut mask = 0u16;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let next = grid.get_grid_square(sq.x + dx, sq.y + dy, sq.z);
                            if (dx != 0 || dy != 0)
                                && sq
                                    .test_collide_special_objects(
                                        &world.sprites,
                                        &world.alias,
                                        next,
                                        &grid,
                                    )
                                    .is_some()
                            {
                                mask |= 1 << ((dx + 1) + (dy + 1) * 3);
                            }
                        }
                    }
                    collision.set_special_blocks(sq.x, sq.y, sq.z, mask);
                }
            }
            let (aw, ah) = (atlas.width as f32, atlas.height as f32);
            let mut instances = Vec::new();
            let mut level_ranges = vec![];
            let mut unresolved = missing;
            let mut meta = Vec::new();
            let mut floor_pass = Vec::new();
            let mut depth_kind = Vec::new();
            // Room of every square inside a room rect (also squares without tiles), numbered by the meta grid's room handle.
            let mut rooms = std::collections::HashMap::new();
            for cy in y0..=y1 {
                for cx in x0..=x1 {
                    let Some(cell) = world.meta_grid.get_cell_data(cx, cy) else {
                        continue;
                    };
                    for r in &cell.room_list {
                        let def = world.meta_grid.room(*r);
                        for q in &def.rects {
                            for yy in q.y..q.y + q.h {
                                for xx in q.x..q.x + q.w {
                                    rooms.insert((xx, yy, def.level), r.0 as i32);
                                }
                            }
                        }
                    }
                }
            }
            // The previous full-cell scan tested every tile in a 256x256 cell even
            // when only an 81-chunk streaming window was resident. Collect exactly
            // the loaded squares while preserving the original (z, y, x) painter order.
            let mut ordered = std::collections::BTreeMap::<i32, Vec<&IsoGridSquare>>::new();
            for ch in chunks {
                for z in ch.get_min_level()..=ch.get_max_level() {
                    for i in 0..64 {
                        if let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) {
                            ordered.entry(z).or_default().push(sq);
                        }
                    }
                }
            }
            for squares in ordered.values_mut() {
                squares.sort_by_key(|sq| (sq.y, sq.x));
            }
            for z in zmin..=zmax {
                level_ranges.push(instances.len() as u32);
                if let Some(squares) = ordered.get(&z) {
                    for &sq in squares {
                        let (gx, gy) = (sq.x, sq.y);
                        let p = iso(gx as f32, gy as f32, z);
                        let (px, py) = (p[0] as i32, p[1] as i32);
                        let room = rooms.get(&(gx, gy, z)).copied().unwrap_or(-1);
                        for o in &sq.objects {
                            let floor = object_in_floor_pass(world, o);
                            // IsoObject.render: the sprite, then renderOverlaySprites, then renderAttachedSprites.
                            for (k, spr) in o
                                .sprite
                                .iter()
                                .chain(overlay_sprite(o).iter())
                                .chain(o.attached_anim_sprite.iter().flatten())
                                .enumerate()
                            {
                                if k == 0 {
                                    let fl = sprite_collision_flags(world, *spr);
                                    if fl != 0 {
                                        collision.add(gx, gy, z, fl);
                                    }
                                }
                                let Some(s) = world
                                    .sprites
                                    .sprite(*spr)
                                    .name
                                    .as_ref()
                                    .and_then(|n| atlas.sprites.get(n))
                                else {
                                    unresolved += 1;
                                    continue;
                                };
                                let x = (px - s.orig_w / 2 + s.off_x) as f32;
                                // renderYOffset (table stacking) is in unscaled pixels; the original multiplies by Core.tileScale (2).
                                let y = (py + TILE_H - s.orig_h + s.off_y) as f32
                                    - o.render_y_offset * 2.0;
                                meta.push((gx, gy, z, room));
                                floor_pass.push(floor);
                                depth_kind.push(drawn_depth_kind(world, o, k, *spr));
                                instances.push(Instance {
                                    rect: [x, y, s.w as f32, s.h as f32],
                                    uv: [
                                        s.ax as f32 / aw,
                                        s.ay as f32 / ah,
                                        (s.ax as i32 + s.w) as f32 / aw,
                                        (s.ay as i32 + s.h) as f32 / ah,
                                    ],
                                    layer: s.layer as f32,
                                });
                            }
                        }
                    }
                }
            }
            level_ranges.push(instances.len() as u32);
            self.instances = instances;
            self.level_ranges = level_ranges;
            self.unresolved = unresolved;
            self.collision = collision;
            self.meta = meta;
            self.floor_pass = floor_pass;
            self.depth_kind = depth_kind;
            self.rooms = rooms;
            pending = matrices;
        }
        // Native square matrices used by movement, path admission and LOS.
        for (x, y, z, c, p, v) in pending {
            if let Some(sq) = state.square_mut(x, y, z) {
                sq.collide_matrix = c;
                sq.path_matrix = p;
                sq.vision_matrix = v;
            }
        }
        self.state = Some(state);
    }

    /// The player's "interact" on doors: flips the nearest ordinary door within reach of (x, y) on level z
    /// (zombie.iso.objects.IsoDoor.ToggleDoorSilent: no locks, keys, sounds or obstruction checks yet; double and
    /// garage doors are left alone) and rebuilds the scene. Returns whether a door was toggled.
    pub fn toggle_door_near(&mut self, x: f32, y: f32, z: i32) -> bool {
        self.toggle_door_near_internal(x, y, z, true)
    }

    pub fn toggle_door_near_unrebuilt(&mut self, x: f32, y: f32, z: i32) -> bool {
        self.toggle_door_near_internal(x, y, z, false)
    }

    fn toggle_door_near_internal(&mut self, x: f32, y: f32, z: i32, rebuild: bool) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let start = (x.floor() as i32, y.floor() as i32, z);
        let Some(st) = self.state.as_ref() else {
            return false;
        };
        let mut best: Option<(f32, DoorTarget)> = None;
        for dir in [
            IsoDirections::N,
            IsoDirections::W,
            IsoDirections::S,
            IsoDirections::E,
        ] {
            let Ok(Some(target)) = self.door_in_direction(start, dir) else {
                continue;
            };
            let Some(obj) = st
                .get_grid_square(target.square.0, target.square.1, z)
                .and_then(|sq| sq.objects.get(target.object_index))
            else {
                continue;
            };
            let Some(edge) = door_context_edge(st, obj, false) else {
                continue;
            };
            let (sx, sy) = (target.square.0 as f32, target.square.1 as f32);
            let (dx, dy) = match edge {
                IsoDirections::N => (sx + 0.5, sy),
                IsoDirections::W => (sx, sy + 0.5),
                IsoDirections::S => (sx + 0.5, sy + 1.0),
                IsoDirections::E => (sx + 1.0, sy + 0.5),
                _ => continue,
            };
            let dist = (dx - x).powi(2) + (dy - y).powi(2);
            if best.is_none_or(|(prev, _)| dist < prev) {
                best = Some((dist, target));
            }
        }
        let Some((_, target)) = best else {
            return false;
        };
        let changed = match self.toggle_door_target_unrebuilt(target) {
            Ok(changed) => changed,
            Err(e) => {
                log::warn!("near door interaction rejected: {e}");
                return false;
            }
        };
        if changed && rebuild {
            self.rebuild();
        }
        changed
    }
}

impl Scene {
    /// Debug overlay: outline dots (5x5 px, atlas block `name`) along the edges of zones, sampled every `step` tiles,
    /// limited to zones that touch the tile box `bx = (x0, y0, x1, y1)`. Rectangles use x..x+w, y..y+h; polygons use their points.
    pub fn zone_dots(
        &self,
        name: &str,
        zones: &[zomboid_content::zones::Zone],
        kind: &str,
        bx: (i32, i32, i32, i32),
        z: i32,
        step: f32,
    ) -> Vec<Instance> {
        let s = self.atlas.sprites[name];
        let (aw, ah) = (self.atlas.width as f32, self.atlas.height as f32);
        let uv = [
            (s.ax as f32 + 1.0) / aw,
            (s.ay as f32 + 1.0) / ah,
            (s.ax as f32 + 4.0) / aw,
            (s.ay as f32 + 4.0) / ah,
        ];
        let mut out = vec![];
        let mut seg = |a: (f32, f32), b: (f32, f32)| {
            let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let n = (len / step).ceil().max(1.0) as i32;
            for i in 0..=n {
                let t = i as f32 / n as f32;
                let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                if x < bx.0 as f32 || x > bx.2 as f32 || y < bx.1 as f32 || y > bx.3 as f32 {
                    continue;
                }
                let p = iso(x, y, z);
                out.push(Instance {
                    rect: [p[0] - 2.5, p[1] - 2.5, 5.0, 5.0],
                    uv,
                    layer: s.layer as f32,
                });
            }
        };
        for q in zones.iter().filter(|q| q.kind == kind && q.z == z) {
            let pts: Vec<(f32, f32)> = if q.points.is_empty() {
                let (x, y, w, h) = (q.x as f32, q.y as f32, q.w as f32, q.h as f32);
                vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            } else {
                q.points.iter().map(|p| (p.0 as f32, p.1 as f32)).collect()
            };
            for i in 0..pts.len() {
                seg(pts[i], pts[(i + 1) % pts.len()]);
            }
        }
        out
    }
}

impl Scene {
    /// Visibility mask measured against the real game (night, player indoors): squares outside the player's room are black.
    /// Keeps instances whose square is in the player's room, plus room-less squares touching it (walls/doors), at every level.
    /// Does nothing if the player's square has no room. Light spill from sources (door cone) is NOT modelled.
    /// zombie.iso.IsoCell.SetCutawayRoomsForPlayer (read from the class file, see docs/COMPATIBILITY.md): the real game shows the player's room
    /// plus the rooms at (x+-1.5, y+-1.5) that the player can see and that lie in front of the facing direction. `probes` adds the four
    /// probe squares WITHOUT the can-see and facing tests (the port has neither yet), so it can over-reveal.
    pub fn retain_rooms(
        &mut self,
        px: f32,
        py: f32,
        z: i32,
        probes: bool,
        los: Option<f32>,
    ) -> Option<i32> {
        let rid = *self.rooms.get(&(px.floor() as i32, py.floor() as i32, z))?;
        let mut set = vec![rid];
        if probes {
            for (dx, dy) in [(-1.5f32, -1.5f32), (1.5, -1.5), (-1.5, 1.5), (1.5, 1.5)] {
                if let Some(&r) =
                    self.rooms
                        .get(&((px + dx).floor() as i32, (py + dy).floor() as i32, z))
                {
                    if r >= 0 && !set.contains(&r) {
                        set.push(r);
                    }
                }
            }
        }
        // "Cutaway" rule measured on two real frames: a room-less square is kept only when the player's room lies on its +x or +y side,
        // i.e. walls on the north/west edges. Walls on the south/east edges (facing the camera) are not drawn by the real game.
        let near = |x: i32, y: i32, zz: i32| {
            [(0, 0), (1, 0), (0, 1)]
                .iter()
                .any(|&(dx, dy)| matches!(self.rooms.get(&(x + dx, y + dy, zz)), Some(r) if set.contains(r)))
        };
        // Squares within `radius` the player has line of sight to: the ported LosUtil.lineClear (the radius itself
        // and what the original does with the result when drawing are still approximations).
        let mut seen = std::collections::HashSet::new();
        if let Some(rad) = los {
            let r = rad.ceil() as i32;
            for x in (px.floor() as i32 - r)..=(px.floor() as i32 + r) {
                for y in (py.floor() as i32 - r)..=(py.floor() as i32 + r) {
                    let (cx, cy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                    let seen_sq = if self.state.is_some() {
                        self.line_clear((px.floor() as i32, py.floor() as i32), (x, y), z)
                    } else {
                        self.collision.los((px, py), (x, y), z)
                    };
                    if cx * cx + cy * cy <= rad * rad && seen_sq {
                        seen.insert((x, y));
                    }
                }
            }
        }
        let keep: Vec<bool> = self
            .meta
            .iter()
            .map(|&(x, y, zz, r)| {
                set.contains(&r) || (r < 0 && near(x, y, zz)) || (zz == z && seen.contains(&(x, y)))
            })
            .collect();
        let (mut inst, mut meta, mut floor_pass, mut depth_kind) = (vec![], vec![], vec![], vec![]);
        for (i, k) in keep.iter().enumerate() {
            if *k {
                inst.push(self.instances[i]);
                meta.push(self.meta[i]);
                floor_pass.push(self.floor_pass[i]);
                depth_kind.push(self.depth_kind[i]);
            }
        }
        // rebuild level starts from the surviving instances' z (instances are already ordered by level)
        let (zmin, n) = (self.min_level, self.level_ranges.len() - 1);
        let starts: Vec<u32> = (0..=n)
            .map(|lv| {
                meta.iter()
                    .take_while(|m| ((m.2 - zmin) as usize) < lv)
                    .count() as u32
            })
            .collect();
        self.instances = inst;
        self.meta = meta;
        self.floor_pass = floor_pass;
        self.depth_kind = depth_kind;
        self.level_ranges = starts;
        self.presentation_bands.flat_levels = None;
        self.invalidate_all_fbo_chunks();
        self.clear = [0.0, 0.0, 0.0];
        Some(rid)
    }
}

#[cfg(test)]
mod collision_oracle_tests {
    use super::*;
    use zomboid_content::tiledefs::Props;

    #[test]
    fn original_floor_pass_uses_solidfloor_or_explicit_render_layer() {
        use zomboid_engine::zombie::iso::sprite::iso_sprite::{IsoSprite, RL_FLOOR};
        assert!(!sprite_in_floor_pass(&IsoSprite::default()));
        assert!(sprite_in_floor_pass(&IsoSprite {
            solidfloor: true,
            ..Default::default()
        }));
        assert!(sprite_in_floor_pass(&IsoSprite {
            render_layer: RL_FLOOR,
            ..Default::default()
        }));
        // AttachedFloor is not itself the floor pass predicate in Java.
        assert!(!sprite_in_floor_pass(&IsoSprite {
            attached_floor: true,
            ..Default::default()
        }));
    }

    #[test]
    fn a_worker_snapshot_keeps_what_play_changed_in_the_rooms() {
        use zomboid_engine::zombie::iso::building_def::BuildingDef;
        use zomboid_engine::zombie::iso::iso_meta_grid::{
            BuildingRef, IsoMetaGrid, IsoRoom, RoomRef,
        };
        use zomboid_engine::zombie::iso::room_def::RoomDef;
        let mut worker = IsoMetaGrid::default();
        worker.room_defs = vec![RoomDef::new(1, "a".into()), RoomDef::new(2, "b".into())];
        worker.building_defs = vec![BuildingDef {
            alarmed: true,
            ..Default::default()
        }];
        let mut live = worker.clone();
        let mut sent = SentIsoTables::default();
        IsoTables::since(&mut sent, &worker)
            .apply(&mut live)
            .unwrap();
        // play
        live.room_defs[0].explored = true;
        live.room_defs[1].done_spawn = true;
        live.building_defs[0].alarmed = false;
        live.building_defs[0].has_been_visited = true;
        let (rooms, buildings) = (live.room_defs.clone(), live.building_defs.clone());
        // a room the worker found meanwhile, in a building of its own; the second room changed there too
        worker.room_defs.push(RoomDef::new(3, "new".into()));
        worker.room_defs[1].building = Some(BuildingRef(1));
        worker.building_defs.push(BuildingDef::default());
        worker.iso_rooms.push(IsoRoom {
            def: RoomRef(2),
            building: 0,
        });
        worker.iso_room_by_id.insert(3, 0);
        let changes = IsoTables::since(&mut sent, &worker);
        assert_eq!(changes.room_defs.entries.len(), 2, "only what changed");
        changes.apply(&mut live).unwrap();
        assert_eq!(live.room_defs[0], rooms[0]);
        assert!(live.room_defs[1].done_spawn);
        assert_eq!(live.room_defs[1].building, Some(BuildingRef(1)));
        assert_eq!(live.room_defs[2], worker.room_defs[2]);
        assert_eq!(live.building_defs[0], buildings[0]);
        assert_eq!(live.building_defs.len(), 2);
        assert_eq!(live.iso_rooms, worker.iso_rooms);
        assert_eq!(live.iso_room_by_id, worker.iso_room_by_id);
        // nothing new: nothing sent
        assert!(IsoTables::since(&mut sent, &worker)
            .room_defs
            .entries
            .is_empty());
    }

    #[test]
    fn depth_fallback_is_independent_of_floor_pass() {
        use zomboid_engine::zombie::iso::sprite::iso_sprite::IsoSprite;
        use SpriteDepthKind as D;
        let owner = ObjectKind::IsoObject;
        let mut sprite = IsoSprite {
            attached_floor: true,
            ..Default::default()
        };
        assert_eq!(sprite_depth_kind(&sprite, &owner), D::Default);
        sprite.properties.set(IsoFlagType::FloorOverlay);
        assert!(!sprite_in_floor_pass(&sprite));
        assert_eq!(sprite_depth_kind(&sprite, &owner), D::Floor);
        let mut wall = IsoSprite {
            cut_n: true,
            ..Default::default()
        };
        wall.properties.set(IsoFlagType::DoorWallN);
        assert_eq!(sprite_depth_kind(&wall, &owner), D::NDoorFrame);
        wall.properties.set(IsoFlagType::doorN);
        assert_eq!(sprite_depth_kind(&wall, &owner), D::WallN);
        wall.cut_w = true;
        assert_eq!(sprite_depth_kind(&wall, &owner), D::WallNW);
        wall.properties.set(IsoFlagType::WallSE);
        assert_eq!(sprite_depth_kind(&wall, &owner), D::WallSE);
        assert_eq!(
            sprite_depth_kind(&sprite, &ObjectKind::IsoWorldInventoryObject),
            D::WorldItem
        );
    }

    #[test]
    #[ignore = "real-content acceptance: loads a complete cell and texture atlas"]
    fn spawn_house_steps_follow_original_collide_matrices() -> anyhow::Result<()> {
        // collideMatrix of four squares of the Rosewood spawn house, printed by the ORIGINAL through
        // tests/original_probe/CollideProbe.java (2026-11-13). Bit (dx+1) + (dy+1)*3 + 9 set = step blocked.
        let observed = [
            ((8303, 11689), 0x7fc2fff),
            ((8300, 11690), 0x7fe69ff),
            ((8301, 11692), 0x7feffff),
            ((8304, 11688), 0x7fcbfff),
        ];
        let root = std::env::var_os("DEADOXIDE_GAME_ROOT")
            .or_else(|| std::env::var_os("PZ_ROOT"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let scene = load_region(&root, 32, 45, 32, 45)?;
        for ((x, y), matrix) in observed {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let blocked = (matrix >> ((dx + 1) + (dy + 1) * 3 + 9)) & 1 == 1;
                    assert_eq!(
                        !scene.collision.can_step((x, y), (x + dx, y + dy), 0),
                        blocked,
                        "from {x},{y} by {dx},{dy}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "real-content acceptance: loads a complete cell, the player's own save and the texture atlas"]
    fn the_players_save_supplies_its_chunks_and_their_overlay_sprites() -> anyhow::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let save = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profile/Saves/Sandbox/2026-11-07_22-34-13");
        if !save.join("map_worldgen.bin").exists() {
            eprintln!("skipped: no save at {}", save.display());
            return Ok(());
        }
        // Chunk files of cell 32,45 in the save folder (chunks 1024..1056 x 1440..1472).
        let mut in_save = 0;
        for wx in 1024..1056 {
            for wy in 1440..1472 {
                in_save += usize::from(save.join(format!("map/{wx}/{wy}.bin")).exists());
            }
        }
        let scene = load_region_from_save(&root, Some(&save), 32, 45, 32, 45)?;
        let state = scene.state.as_ref().ok_or_else(|| anyhow!("no state"))?;
        assert!(in_save > 0);
        assert_eq!(state.loaded_from_save, in_save, "every chunk file loads");
        // Overlay sprites of two bookshelves in the spawn house, as the ORIGINAL's IsoChunk.LoadFromDisk leaves them
        // (tests/original_probe/ChunkSaveProbe.java on this save, 2026-11-14).
        for ((x, y), base, overlay) in [
            (
                (8304, 11688),
                "furniture_shelving_01_40",
                "books&misc_01_62",
            ),
            (
                (8305, 11693),
                "furniture_shelving_01_41",
                "books&misc_02_63",
            ),
        ] {
            let sq = state
                .get_grid_square(x, y, 0)
                .ok_or_else(|| anyhow!("no square {x},{y}"))?;
            let name = |s: SpriteRef| state.world.sprites.sprite(s).name.clone();
            let found = sq.objects.iter().find_map(|o| {
                (o.sprite.and_then(name).as_deref() == Some(base))
                    .then(|| overlay_sprite(o).and_then(name))
            });
            assert_eq!(found, Some(Some(overlay.to_string())), "{x},{y}");
            assert!(
                scene.atlas.sprites.contains_key(overlay),
                "{overlay} in atlas"
            );
        }
        Ok(())
    }

    #[test]
    #[ignore = "real-content acceptance: loads a complete cell and texture atlas"]
    fn opening_the_spawn_house_door_lets_the_player_through() -> anyhow::Result<()> {
        // (8288, 11702, 0) holds the closed west-edge door fixtures_doors_02_4 of the house's back room
        // (ChunkObjectsProbe output of the original, chunk 1036,1462, square 0,6).
        let root = std::env::var_os("DEADOXIDE_GAME_ROOT")
            .or_else(|| std::env::var_os("PZ_ROOT"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let mut scene = load_region(&root, 32, 45, 32, 45)?;
        let (inside, outside) = ((8288, 11702), (8287, 11702));
        assert!(
            !scene.collision.can_step(inside, outside, 0),
            "closed door blocks"
        );
        assert!(scene.toggle_door_near(8288.4, 11702.5, 0));
        assert!(
            scene.collision.can_step(inside, outside, 0),
            "open door lets through"
        );
        assert!(scene.collision.can_step(outside, inside, 0));
        assert!(scene.toggle_door_near(8288.4, 11702.5, 0));
        assert!(
            !scene.collision.can_step(inside, outside, 0),
            "closed again"
        );
        Ok(())
    }

    #[test]
    #[ignore = "real-content acceptance: loads a complete cell and texture atlas"]
    fn walking_the_staircase_changes_the_floor() -> anyhow::Result<()> {
        // A north-facing staircase of the original map: bottom (8118, 11614, 0), middle 11613, top 11612
        // (StairsProbe output of the original). Walk up from the south, then back down.
        let root = std::env::var_os("DEADOXIDE_GAME_ROOT")
            .or_else(|| std::env::var_os("PZ_ROOT"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let scene = load_region(&root, 31, 45, 31, 45)?;
        let mut m = Mover {
            x: 8118.5,
            y: 11615.5,
            z: 0.0,
        };
        let mut heights = vec![m.z];
        for _ in 0..60 {
            assert!(scene.move_character(&mut m, 0.0, -0.1), "blocked at {m:?}");
            heights.push(m.z);
        }
        assert!(
            heights.windows(2).all(|w| w[1] >= w[0]),
            "height never drops on the way up: {heights:?}"
        );
        assert_eq!(m.z, 1.0, "arrived on the upper floor at {m:?}");
        assert_eq!(scene.current_square(m.x, m.y, m.z), Some((8118, 11610, 1)));
        for _ in 0..60 {
            assert!(
                scene.move_character(&mut m, 0.0, 0.1),
                "blocked on the way down at {m:?}"
            );
        }
        assert_eq!(scene.current_square(m.x, m.y, m.z), Some((8118, 11615, 0)));
        // doStairs leaves the height of the last point on the bottom stair; the original does the same (MoverProbe).
        assert!(m.z < 0.1, "{m:?}");
        Ok(())
    }

    #[test]
    #[ignore = "real-content acceptance: loads a complete cell and texture atlas"]
    fn real_water_square_is_wired_into_loaded_scene() -> anyhow::Result<()> {
        let root = std::env::var_os("DEADOXIDE_GAME_ROOT")
            .or_else(|| std::env::var_os("PZ_ROOT"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        // (1, 4803, 0) holds the water tile blends_natural_02_0: found by scanning the lotpack of cell 0_18 (2026-11-11).
        let (x, y) = (1, 4803);
        let scene = load_region(&root, 0, 18, 0, 18)?;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            assert!(
                !scene.collision.can_step((x, y), (x + dx, y + dy), 0),
                "water source at {x},{y}, direction {dx},{dy}"
            );
        }
        println!("real water square: {x},{y},0");
        Ok(())
    }

    #[test]
    fn real_water_tile_uses_original_measured_collision_flags() -> anyhow::Result<()> {
        let root = std::env::var_os("DEADOXIDE_GAME_ROOT")
            .or_else(|| std::env::var_os("PZ_ROOT"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
        let defs = TileDefs::load(&root)?;
        // The installed newtiledefinitions.tiles.txt declares these three
        // properties together. WaterProbe records blocked entry and exit.
        let tile = "blends_natural_02_0";
        for prop in ["water", "solidtrans", "solidfloor"] {
            assert!(defs.has(tile, prop), "{tile} missing {prop}");
        }
        let mut c = Collision::default();
        c.add(1, 0, 0, tile_collision_flags(&defs, tile));
        assert!(!c.can_step((0, 0), (1, 0), 0));
        assert!(!c.can_step((1, 0), (0, 0), 0));
        Ok(())
    }

    #[test]
    fn water_solidtrans_window_destination_blocks_entry() {
        // WaterWindowProbe: eastward cases 48 and 56 differ only by water.
        let line = include_str!("../../../tests/golden/collision_water_window.txt")
            .lines()
            .next()
            .expect("east oracle");
        let (direction, bits) = line.split_once(':').expect("oracle line");
        assert_eq!(direction, "1,0");
        let mut defs = TileDefs::default();
        for name in ["water", "solidtrans", "windowN"] {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        for mask in [48usize, 56] {
            let mut c = Collision::default();
            for (bit, name) in ["water", "solidtrans", "windowN"].iter().enumerate() {
                if mask & (1 << (bit + 3)) != 0 {
                    c.add(1, 0, 0, tile_collision_flags(&defs, name));
                }
            }
            assert_eq!(
                !c.can_step((0, 0), (1, 0), 0),
                bits.as_bytes()[mask] == b'1'
            );
        }
    }

    #[test]
    fn water_and_window_on_both_squares_match_original() {
        let names = ["water", "solidtrans", "windowN"];
        let mut defs = TileDefs::default();
        for name in names {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut count = 0;
        for line in include_str!("../../../tests/golden/collision_water_window.txt").lines() {
            let (direction, bits) = line.split_once(':').expect("oracle line");
            let (dx, dy) = direction.split_once(',').expect("direction");
            let to = (
                dx.parse::<i32>().expect("dx"),
                dy.parse::<i32>().expect("dy"),
            );
            assert_eq!(bits.len(), 64);
            for (mask, expected) in bits.bytes().enumerate() {
                let mut c = Collision::default();
                for (square, shift) in [((0, 0), 0), (to, 3)] {
                    for (bit, name) in names.iter().enumerate() {
                        if mask & (1 << (shift + bit)) != 0 {
                            c.add(square.0, square.1, 0, tile_collision_flags(&defs, name));
                        }
                    }
                }
                assert_eq!(
                    !c.can_step((0, 0), to, 0),
                    expected == b'1',
                    "{direction} mask {mask}"
                );
                count += 1;
            }
        }
        assert_eq!(count, 256);
    }

    #[test]
    fn adjacent_window_and_hoppable_flags_match_original() {
        let names = [
            "solidtrans",
            "windowN",
            "windowW",
            "WindowN",
            "WindowW",
            "HoppableN",
            "HoppableW",
        ];
        let mut defs = TileDefs::default();
        for name in names {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut count = 0;
        for line in include_str!("../../../tests/golden/collision_adjacent_window.txt").lines() {
            let (input, expected) = line.split_once(':').expect("oracle line");
            let values: Vec<i32> = input
                .split(',')
                .map(|s| s.parse().expect("oracle integer"))
                .collect();
            assert_eq!(values.len(), 3);
            let (x, y, mask) = (values[0], values[1], values[2]);
            let mut c = Collision::default();
            c.add(0, 0, 0, tile_collision_flags(&defs, "solidtrans"));
            for (bit, name) in names.iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    c.add(x, y, 0, tile_collision_flags(&defs, name));
                }
            }
            assert_eq!(!c.can_step((-1, 0), (0, 0), 0), expected == "1", "{input}");
            count += 1;
        }
        assert_eq!(count, 1152);
    }

    #[test]
    fn adjacent_window_flags_match_original_all_directions() {
        let names = [
            "solidtrans",
            "windowN",
            "windowW",
            "WindowN",
            "WindowW",
            "HoppableN",
            "HoppableW",
        ];
        let mut defs = TileDefs::default();
        for name in names {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut count = 0;
        for line in
            include_str!("../../../tests/golden/collision_adjacent_window_directions.txt").lines()
        {
            let (input, expected) = line.split_once(':').expect("oracle line");
            let values: Vec<i32> = input
                .split(',')
                .map(|s| s.parse().expect("oracle integer"))
                .collect();
            assert_eq!(values.len(), 5);
            let (sx, sy, x, y, mask) = (values[0], values[1], values[2], values[3], values[4]);
            let mut c = Collision::default();
            c.add(0, 0, 0, tile_collision_flags(&defs, "solidtrans"));
            for (bit, name) in names.iter().enumerate() {
                if mask & (1 << bit) != 0 {
                    c.add(x, y, 0, tile_collision_flags(&defs, name));
                }
            }
            assert_eq!(!c.can_step((sx, sy), (0, 0), 0), expected == "1", "{input}");
            count += 1;
        }
        assert_eq!(count, 9216);
    }

    #[test]
    fn window_and_solidtrans_match_original_square_cases() {
        let names = [
            "solidtrans",
            "windowN",
            "windowW",
            "WindowN",
            "WindowW",
            "collideN",
            "collideW",
            "transparentN",
            "transparentW",
        ];
        let mut defs = TileDefs::default();
        for name in names {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut checked = 0;
        for line in include_str!("../../../tests/golden/collision_window_solid.txt").lines() {
            let (direction, bits) = line.split_once(':').expect("oracle line");
            let (dx, dy) = direction.split_once(',').expect("oracle direction");
            let to = (
                dx.parse::<i32>().expect("dx"),
                dy.parse::<i32>().expect("dy"),
            );
            assert_eq!(bits.len(), 512);
            for (mask, expected) in bits.bytes().enumerate() {
                let mut collision = Collision::default();
                for (bit, name) in names.iter().enumerate() {
                    if mask & (1 << bit) != 0 {
                        collision.add(to.0, to.1, 0, tile_collision_flags(&defs, name));
                    }
                }
                assert_eq!(
                    !collision.can_step((0, 0), to, 0),
                    expected == b'1',
                    "direction={direction} mask={mask}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 4096);
    }

    #[test]
    fn mixed_solid_and_window_flags_match_original_square_cases() {
        let names = [
            "solid",
            "solidtrans",
            "windowN",
            "windowW",
            "WindowN",
            "WindowW",
            "collideN",
            "collideW",
            "transparentN",
            "transparentW",
        ];
        let mut defs = TileDefs::default();
        for name in names {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut checked = 0;
        for line in include_str!("../../../tests/golden/collision_mixed_solid_window.txt").lines() {
            let (direction, bits) = line.split_once(':').expect("oracle line");
            let (dx, dy) = direction.split_once(',').expect("oracle direction");
            let to = (
                dx.parse::<i32>().expect("dx"),
                dy.parse::<i32>().expect("dy"),
            );
            assert_eq!(bits.len(), 1024);
            for (mask, expected) in bits.bytes().enumerate() {
                let mut collision = Collision::default();
                for (bit, name) in names.iter().enumerate() {
                    if mask & (1 << bit) != 0 {
                        collision.add(to.0, to.1, 0, tile_collision_flags(&defs, name));
                    }
                }
                assert_eq!(
                    !collision.can_step((0, 0), to, 0),
                    expected == b'1',
                    "direction={direction} mask={mask}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 8192);
    }

    #[test]
    fn water_and_solidtrans_match_original_cardinal_samples() {
        // The original-side fixture uses water, solidtrans and solidfloor on
        // the source and destination; model each property as a separate tile.
        let mut defs = TileDefs::default();
        for name in ["water", "solidtrans", "solidfloor"] {
            defs.tiles
                .insert(name.into(), Props::from([(name.into(), String::new())]));
        }
        let mut checked = 0;
        for line in include_str!("../../../tests/golden/collision_water.txt").lines() {
            let (direction, bits) = line.split_once(':').expect("oracle line");
            let (dx, dy) = direction.split_once(',').expect("oracle direction");
            let to = (
                dx.parse::<i32>().expect("dx"),
                dy.parse::<i32>().expect("dy"),
            );
            assert_eq!(bits.len(), 64);
            for (mask, expected) in bits.bytes().enumerate() {
                let mut collision = Collision::default();
                for (square, shift) in [((0, 0), 0), (to, 3)] {
                    for (bit, name) in ["water", "solidtrans", "solidfloor"]
                        .into_iter()
                        .enumerate()
                    {
                        if mask & (1 << (shift + bit)) != 0 {
                            collision.add(square.0, square.1, 0, tile_collision_flags(&defs, name));
                        }
                    }
                }
                assert_eq!(
                    !collision.can_step((0, 0), to, 0),
                    expected == b'1',
                    "direction={direction} mask={mask}"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 256);
    }

    #[test]
    fn static_square_flags_match_original_adjacent_samples() {
        // Expected blocked states came from tests/original_probe/CollisionProbe.java.
        // Each pair is forward/reverse, with the flags on the eastern or southern square.
        type Case = (&'static [&'static str], (bool, bool), (bool, bool));
        let cases: &[Case] = &[
            (&[], (false, false), (false, false)),
            (&["solid"], (true, false), (true, false)),
            (&["solidtrans"], (true, false), (true, false)),
            (&["collideW"], (true, true), (false, false)),
            (&["collideN"], (false, false), (true, true)),
            (&["WallW"], (false, false), (false, false)),
            (&["WallN"], (false, false), (false, false)),
            (&["doorW"], (false, false), (false, false)),
            (&["windowW"], (false, false), (false, false)),
            (&["collideW", "doorW"], (true, true), (false, false)),
            (&["collideW", "windowW"], (true, true), (false, false)),
            (&["WallW", "collideW"], (true, true), (false, false)),
            (&["WallN", "collideN"], (false, false), (true, true)),
        ];
        for (properties, east, south) in cases {
            let mut defs = TileDefs::default();
            let props: Props = properties
                .iter()
                .map(|p| (p.to_string(), String::new()))
                .collect();
            defs.tiles.insert("probe".into(), props);
            for (to, expected) in [((1, 0), east), ((0, 1), south)] {
                let mut collision = Collision::default();
                collision.add(to.0, to.1, 0, tile_collision_flags(&defs, "probe"));
                let result = (
                    !collision.can_step((0, 0), to, 0),
                    !collision.can_step(to, (0, 0), 0),
                );
                assert_eq!(result, *expected, "properties={properties:?}, to={to:?}");
            }
        }
    }
}

#[cfg(test)]
mod world_stream_unit_tests {
    use super::*;

    #[test]
    fn worldgen_handshake_changes_mark_only_changed_saved_chunks() {
        let mut chunks = [
            IsoChunk::new(1, 2),
            IsoChunk::new(1, 3),
            IsoChunk::new(1, 4),
        ];
        chunks[0].save = Some(Box::new(ChunkSave::default()));
        chunks[1].save = Some(Box::new(ChunkSave::default()));
        let before = saved_worldgen_stamps(&chunks);
        chunks[0].save.as_mut().unwrap().blending_modified[0] = true;
        chunks[2].save = Some(Box::new(ChunkSave::default()));
        assert_eq!(
            changed_worldgen_stamps(&chunks, &before).collect::<Vec<_>>(),
            vec![(1, 2)]
        );
    }

    #[test]
    fn clean_chunk_cache_is_bounded_but_changed_chunks_are_never_dropped() {
        let mut stream = WorldStreamState {
            root: std::path::PathBuf::new(),
            save: None,
            rand: RandAbstract::new(java::Random::new(1)),
            locked_houses: 6,
            blood_lifespan: 0,
            window: ChunkWindow {
                cx: 0,
                cy: 0,
                radius: 4,
            },
            persist_worldgen: false,
            zones: Vec::new(),
            lotpack_cache: None,
            texture_catalog: None,
            parked: HashMap::new(),
            parking_order: VecDeque::new(),
            dirty: HashSet::new(),
            pending_save: HashSet::new(),
            own_chunks: HashSet::new(),
            erosion: None,
            waiting_changes: HashMap::new(),
            kept_files: HashSet::new(),
        };
        stream.dirty.insert((0, 0));
        for x in 0..300 {
            stream.park(IsoChunk::new(x, 0));
        }
        assert!(
            stream.parked.contains_key(&(0, 0)),
            "a changed chunk must survive eviction"
        );
        assert!(
            stream.parked.len() <= 82,
            "the clean cache must stay bounded"
        );
        assert!(
            stream.parked.contains_key(&(299, 0)),
            "the newest chunk is resident"
        );
    }
}

#[cfg(test)]
mod async_stream_parity_tests {
    use super::*;
    use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;

    /// Exercise the real client-side loader in a cell with no authored lotheader.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn procedural_chunks_stream_without_lotheaders() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT")
                .map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT to the installed game directory"))?,
        );
        let (x, y) = (-1000.0, -1000.0);
        let mut scene = load_streaming(&root, None, x, y, 1, false)?;
        let state = scene
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing scene state"))?;
        assert!(state.world.meta_grid.get_header(-4, -4).is_none());
        assert_eq!(state.chunks.len(), 9);
        assert!(state
            .chunks
            .iter()
            .all(|ch| (0..8).all(|sy| (0..8).all(|sx| ch
                .get_grid_square(sx, sy, 0)
                .is_some_and(|sq| !sq.objects.is_empty())))));
        let (dest_x, dest_y) = (x + 32.0, y + 32.0);
        let dest = ChunkWindow::for_player(dest_x, dest_y, 1).map_err(|e| anyhow!(e))?;
        scene.stream_around_budget_projected(dest_x, dest_y, x, y, 1)?;
        assert!(
            scene.stream_chunk_resident(dest.cx, dest.cy),
            "destination must load in the first batch"
        );
        for _ in 0..9 {
            if scene.stream_around_budget(dest_x, dest_y, 1)?.is_none() {
                break;
            }
        }
        let state = scene
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing scene state"))?;
        assert_eq!(state.chunks.len(), 9);
        assert!(state.chunks.iter().all(|ch| dest.contains(ch.wx, ch.wy)));
        Ok(())
    }

    /// Convert sprite references to common handles keyed by the actual sprite
    /// names. Only the test uses this: production translation is done in
    /// `accept_stream_snapshot` and must remain unchanged.
    fn canonicalize_chunk_sprites(
        chunk: &mut IsoChunk,
        sprites: &IsoSpriteManager,
        canonical: &mut HashMap<String, SpriteRef>,
    ) {
        let mut remap = |value: &mut Option<SpriteRef>| {
            let Some(reference) = *value else {
                return;
            };
            let sprite = sprites.sprite(reference);
            let key = sprite
                .name
                .as_ref()
                .or(sprite.texture_name.as_ref())
                .cloned()
                .unwrap_or_else(|| format!("unnamed-id:{}", sprite.id));
            let id = if let Some(id) = canonical.get(&key) {
                *id
            } else {
                let id = SpriteRef(canonical.len() as u32);
                canonical.insert(key, id);
                id
            };
            *value = Some(id);
        };
        for z in chunk.get_min_level()..=chunk.get_max_level() {
            for i in 0..64 {
                let Some(square) = chunk.get_grid_square_mut(i % 8, i / 8, z) else {
                    continue;
                };
                for object in &mut square.objects {
                    remap(&mut object.sprite);
                    if let Some(attached) = &mut object.attached_anim_sprite {
                        for sprite in attached {
                            let mut value = Some(*sprite);
                            remap(&mut value);
                            if let Some(mapped) = value {
                                *sprite = mapped;
                            }
                        }
                    }
                    match &mut object.kind {
                        ObjectKind::IsoDoor(door) => {
                            remap(&mut door.open_sprite);
                            remap(&mut door.closed_sprite);
                        }
                        ObjectKind::IsoThumpable(door) => {
                            remap(&mut door.open_sprite);
                            remap(&mut door.closed_sprite);
                        }
                        ObjectKind::IsoWindow(window) => {
                            remap(&mut window.open_sprite);
                            remap(&mut window.closed_sprite);
                            remap(&mut window.smashed_sprite);
                            remap(&mut window.glass_removed_sprite);
                        }
                        ObjectKind::IsoCurtain(curtain) => {
                            remap(&mut curtain.open_sprite);
                            remap(&mut curtain.closed_sprite);
                        }
                        _ => {}
                    }
                    if let Some(save) = &mut object.save {
                        remap(&mut save.overlay_sprite);
                        for splat in &mut save.wall_blood_splats {
                            remap(&mut splat.sprite);
                        }
                        if let zomboid_engine::zombie::iso::chunk_save::ClassSave::Barbecue {
                            normal,
                            no_tank,
                            ..
                        } = &mut save.class
                        {
                            remap(normal);
                            remap(no_tank);
                        }
                    }
                }
            }
        }
    }

    /// The streamed squares carry indices into the worker's runtime rooms/buildings (IsoMetaGrid.getRoomByID creates them while
    /// chunks load); the foreground grid must hold the same tables, or anything that follows a square's room/building index
    /// (the cutaway's `building_of`) indexes out of bounds. Found as a panic in the windowed client.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn streamed_mirror_holds_the_workers_rooms_and_buildings() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let (x, y) = (8036.5, 11561.5);
        let mut worker = load_streaming(&root, None, x, y, 1, false)?;
        let mut main = load_streaming(&root, None, x, y, 1, false)?;
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            true,
        )?)?;
        let w = &worker.state.as_ref().unwrap().world.meta_grid;
        let m = &main.state.as_ref().unwrap().world.meta_grid;
        assert!(!w.iso_buildings.is_empty(), "the worker loaded a building");
        assert_eq!(m.iso_buildings.len(), w.iso_buildings.len());
        assert_eq!(m.iso_rooms.len(), w.iso_rooms.len());
        let st = main.state.as_ref().unwrap();
        let mut seen = 0;
        for chunk in &st.chunks {
            for z in chunk.get_min_level()..=chunk.get_max_level() {
                for sq in chunk.get_squares_for_level(z).iter().flatten() {
                    if let Some(b) = sq.roof_hide_building {
                        assert!(b < m.iso_buildings.len());
                        seen += 1;
                    }
                    if let Some(r) = sq.room {
                        assert!(r < m.iso_rooms.len());
                    }
                }
            }
        }
        eprintln!("{seen} squares with roof_hide_building checked");
        Ok(())
    }

    /// Independently assert original authored sprite collision after streaming;
    /// comparing two streamed scenes alone could let both share stale flags.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn streamed_authored_obstacles_retain_collision() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let (x, y) = (8252.5, 11689.5);
        let destination = (8276.5, 11689.5);
        let mut worker = load_streaming(&root, None, x, y, 1, false)?;
        let mut main = load_streaming(&root, None, x, y, 1, false)?;
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            true,
        )?)?;
        assert!(!main.stream_chunk_resident(1034, 1460));
        for _ in 0..16 {
            let Some(report) =
                worker.stream_around_budget_unrebuilt(destination.0, destination.1, 1)?
            else {
                break;
            };
            let include_atlas = report.atlas_changed;
            main.accept_stream_snapshot(worker.stream_snapshot(
                &mut cache,
                report,
                include_atlas,
            )?)?;
        }
        let check = |scene: &Scene| {
            let st = scene.state.as_ref().expect("resident world");
            for (at, name, flags) in [
                (
                    (8272, 11685, 0),
                    "fencing_01_33",
                    vec![IsoFlagType::HoppableN, IsoFlagType::collideN],
                ),
                (
                    (8277, 11692, 0),
                    "furniture_storage_01_38",
                    vec![IsoFlagType::solid],
                ),
                (
                    (8277, 11694, 0),
                    "furniture_bedding_01_53",
                    vec![IsoFlagType::solidtrans],
                ),
                (
                    (8276, 11690, 0),
                    "walls_exterior_wooden_01_30",
                    vec![IsoFlagType::collideN, IsoFlagType::collideW],
                ),
            ] {
                let sq = st
                    .get_grid_square(at.0, at.1, at.2)
                    .expect("authored fixture loaded");
                assert!(
                    sq.objects.iter().filter_map(|o| o.sprite).any(|r| st
                        .world
                        .sprites
                        .sprite(r)
                        .name
                        .as_deref()
                        == Some(name)),
                    "fixture sprite {name} at {at:?} missing"
                );
                for f in flags {
                    assert!(sq.has(f), "streamed {name} at {at:?} lost {f:?}");
                }
            }
        };
        check(&worker);
        check(&main);
        // Check both directions of the north edge of the actual fence and
        // the ordinary solid furniture; test actual mover, not just flags.
        for (from, dx, dy) in [
            ((8272, 11685, 0), 0, -1),
            ((8272, 11684, 0), 0, 1),
            ((8277, 11691, 0), 0, 1),
            ((8276, 11690, 0), -1, 0),
        ] {
            assert!(
                main.test_collide_adjacent(from, dx, dy, 0),
                "streamed collision missing at {from:?}"
            );
            let mut m = MovingObject::new(
                from.0 as f32 + 0.5,
                from.1 as f32 + 0.5,
                from.2 as f32,
                Some(from),
            );
            for _ in 0..20 {
                m.lx = m.x;
                m.ly = m.y;
                m.nx = m.x + dx as f32 * 0.07;
                m.ny = m.y + dy as f32 * 0.07;
                main.postupdate_for(&mut m, true);
                assert_eq!(
                    m.current,
                    Some(from),
                    "mover crossed blocked streamed edge at {from:?}"
                );
            }
        }
        Ok(())
    }

    /// Original MovedBinPlayerProbe: the same real authored sprite is
    /// walkable until the runtime movedThumpable state is set. This is a
    /// controlled saved-object state, not a furniture-placement implementation.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn real_moved_bin_collision_publication() -> Result<()> {
        use zomboid_engine::zombie::iso::chunk_save::ObjectSave;
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let from = (8267, 11659, 0);
        let to = (8268, 11659, 0);
        let mut worker = load_streaming(&root, None, 8268.5, 11659.5, 1, false)?;
        let mut main = load_streaming(&root, None, 8268.5, 11659.5, 1, false)?;
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            true,
        )?)?;
        let check = |scene: &Scene, moved: bool| {
            let st = scene.state.as_ref().unwrap();
            let sq = st.get_grid_square(to.0, to.1, to.2).unwrap();
            assert_eq!(
                st.world
                    .sprites
                    .sprite(sq.objects[1].sprite.unwrap())
                    .name
                    .as_deref(),
                Some("trashcontainers_01_16")
            );
            assert!(!sq.has(IsoFlagType::solid) && !sq.has(IsoFlagType::solidtrans));
            assert_eq!(
                sq.get_special_solid(&st.world.sprites, st),
                moved.then_some(1)
            );
            assert_eq!(scene.test_collide_adjacent(from, 1, 0, 0), moved);
            let mut m = MovingObject::new(8267.5, 11659.5, 0.0, Some(from));
            for tick in 1..=20 {
                m.lx = m.x;
                m.ly = m.y;
                m.nx = m.x + 0.07;
                m.ny = m.y;
                scene.postupdate_for(&mut m, true);
                // Raw coordinates and direction from actual original IsoPlayer.postupdate.
                assert_eq!(
                    m.x.to_bits(),
                    if moved {
                        0x46012e00
                    } else {
                        0x46012e00 + 0x48 * tick
                    }
                );
                assert_eq!(m.y.to_bits(), 0x46362e00);
                assert_eq!(m.current, Some(if moved || tick < 8 { from } else { to }));
                assert_eq!(m.collided_e, moved);
            }
        };
        check(&worker, false);
        check(&main, false);
        let st = worker.state.as_mut().unwrap();
        let sq = st.square_mut(to.0, to.1, to.2).unwrap();
        sq.objects[1].save = Some(Box::new(ObjectSave {
            moved_thumpable: true,
            ..Default::default()
        }));
        let key = (to.0.div_euclid(8), to.1.div_euclid(8));
        st.stream.as_mut().unwrap().dirty.insert(key);
        worker.stream_touched.insert(key);
        check(&worker, true);
        check(&main, false);
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            false,
        )?)?;
        check(&main, true);
        Ok(())
    }

    /// Real-game regression check for the batching adaptation. The synchronous
    /// path was previously checked against the Java WorldGen oracles; here both
    /// update schedules must end with identical resident chunk objects/states.
    /// Run explicitly with DEADOXIDE_GAME_ROOT set to the installed game folder.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn streamed_two_chunk_batches_match_single_batch() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT")
                .map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT to the installed game directory"))?,
        );
        let (x, y) = (41.0 * 256.0 + 116.0, 39.0 * 256.0 + 116.0);
        let mut synchronous = load_streaming(&root, None, x, y, 2, false)?;
        let mut batched = load_streaming(&root, None, x, y, 2, false)?;
        let dest = (x + 8.5, y);
        synchronous.stream_around(dest.0, dest.1)?;
        for _ in 0..32 {
            if batched.stream_around_budget(dest.0, dest.1, 2)?.is_none() {
                break;
            }
        }
        let sync_chunks = &synchronous
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing synchronous state"))?
            .chunks;
        let batch_chunks = &batched
            .state
            .as_ref()
            .ok_or_else(|| anyhow!("missing batched state"))?
            .chunks;
        let a: HashMap<_, _> = sync_chunks.iter().map(|c| ((c.wx, c.wy), c)).collect();
        let b: HashMap<_, _> = batch_chunks.iter().map(|c| ((c.wx, c.wy), c)).collect();
        assert_eq!(a, b, "incremental postprocessing changed a chunk");
        assert_eq!(synchronous.instances.len(), batched.instances.len());
        Ok(())
    }

    /// This is the regression that protects the expensive render/collision
    /// refactor: the final chunk-based scene must be byte-for-byte identical to
    /// the old full rebuild, including its global (z, y, x) painter order.
    #[test]
    #[ignore = "requires the player's installed Project Zomboid data"]
    fn streamed_incremental_presentation_matches_full_rebuild() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT")
                .map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT to the installed game directory"))?,
        );
        let (x, y) = (41.0 * 256.0 + 116.0, 39.0 * 256.0 + 116.0);
        let mut worker = load_streaming(&root, None, x, y, 2, false)?;
        let mut main = load_streaming(&root, None, x, y, 2, false)?;
        let mut full = load_streaming(&root, None, x, y, 2, false)?;
        let mut cache = StreamSnapshotCache::default();

        let assert_equal = |a: &Scene, b: &Scene| {
            assert_eq!(a.level_ranges, b.level_ranges, "z-range painter order");
            assert_eq!(a.min_level, b.min_level);
            assert_eq!(a.unresolved, b.unresolved);
            assert_eq!(a.meta, b.meta, "instance metadata order");
            assert_eq!(
                a.floor_pass, b.floor_pass,
                "floor pass classification after streaming"
            );
            assert_eq!(
                a.floor_pass.len(),
                a.instances.len(),
                "floor metadata alignment"
            );
            assert_eq!(a.depth_kind, b.depth_kind, "depth metadata after streaming");
            assert_eq!(
                a.depth_kind.len(),
                a.instances.len(),
                "depth metadata alignment"
            );
            assert_eq!(a.rooms, b.rooms, "room cache changed");
            assert!(
                bytemuck::cast_slice::<Instance, u8>(&a.instances)
                    == bytemuck::cast_slice::<Instance, u8>(&b.instances),
                "instance bytes differ from the original full rebuild"
            );
            for chunk in &b.state.as_ref().expect("full state").chunks {
                for z in chunk.get_min_level()..=chunk.get_max_level() {
                    for i in 0..64 {
                        let (tx, ty) = (chunk.wx * 8 + i % 8, chunk.wy * 8 + i / 8);
                        assert_eq!(
                            a.collision.collide_matrix(tx, ty, z),
                            b.collision.collide_matrix(tx, ty, z),
                            "collide matrix at {tx},{ty},{z}"
                        );
                        let native = |scene: &Scene| {
                            scene
                                .state
                                .as_ref()
                                .unwrap()
                                .get_grid_square(tx, ty, z)
                                .map(|sq| (sq.collide_matrix, sq.path_matrix, sq.vision_matrix))
                        };
                        assert_eq!(native(a), native(b), "native matrices at {tx},{ty},{z}");
                        if let Some((matrix, _, _)) = native(a) {
                            assert_eq!(
                                Some(matrix),
                                a.collision.collide_matrix(tx, ty, z),
                                "native/presentation collision at {tx},{ty},{z}"
                            );
                        }
                        for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
                            assert_eq!(
                                a.collision.can_step((tx, ty), (tx + dx, ty + dy), z),
                                b.collision.can_step((tx, ty), (tx + dx, ty + dy), z),
                                "movement collision at {tx},{ty},{z}"
                            );
                        }
                    }
                }
            }
        };
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport {
                atlas_changed: true,
                ..Default::default()
            },
            true,
        )?)?;
        // Different initial packing ties are possible in two independently
        // created scenes; compare with the same atlas that the worker sent.
        full.atlas = main.atlas.clone();
        full.rebuild();
        assert_equal(&main, &full);
        let unchanged = worker.stream_snapshot(&mut cache, StreamReport::default(), false)?;
        assert!(
            unchanged.chunks.is_empty() && unchanged.presentations.is_empty(),
            "unchanged chunks must not be republished"
        );

        let destination = (x + 8.5, y);
        full.stream_around(destination.0, destination.1)?;
        let mut loaded = 0;
        for _ in 0..32 {
            let Some(report) =
                worker.stream_around_budget_unrebuilt(destination.0, destination.1, 1)?
            else {
                break;
            };
            loaded += report.loaded;
            let atlas_changed = report.atlas_changed;
            let snapshot = worker.stream_snapshot(&mut cache, report, atlas_changed)?;
            assert!(
                snapshot.presentations.len() <= 25,
                "one new chunk should affect only resident neighbour presentations"
            );
            main.accept_stream_snapshot(snapshot)?;
        }
        assert!(loaded > 0, "streaming test never loaded a chunk");
        full.atlas = main.atlas.clone();
        full.rebuild();
        assert_equal(&main, &full);
        let foreground = main.state.as_ref().expect("main state");
        let reference = full.state.as_ref().expect("full state");
        assert_eq!(
            foreground.chunks.len(),
            reference.chunks.len(),
            "number of resident native chunks"
        );
        let mut canonical = HashMap::new();
        for left in &foreground.chunks {
            let key = (left.wx, left.wy);
            let right = reference
                .chunk_index
                .get(&key)
                .map(|&index| &reference.chunks[index])
                .unwrap_or_else(|| panic!("missing native reference chunk at {key:?}"));
            // SpriteRef is an index in each IsoSpriteManager. The foreground,
            // worker and reference own independent sprite managers: equal sprite
            // names can have different indices. Canonicalise *only* these handles
            // before comparing the complete native IsoChunk fields.
            let mut left = left.clone();
            let mut right = right.clone();
            canonicalize_chunk_sprites(&mut left, &foreground.world.sprites, &mut canonical);
            canonicalize_chunk_sprites(&mut right, &reference.world.sprites, &mut canonical);
            if left != right {
                if left.save != right.save {
                    panic!(
                        "native chunk {key:?}: save/WorldGen state differs: {:?} vs {:?}",
                        left.save, right.save
                    );
                }
                if left.erosion != right.erosion || left.loaded != right.loaded {
                    panic!("native chunk {key:?}: erosion/loaded state differs");
                }
                for z in left.get_min_level().min(right.get_min_level())
                    ..=left.get_max_level().max(right.get_max_level())
                {
                    for i in 0..64 {
                        let (lx, ly) = (i % 8, i / 8);
                        let (a, b) = (
                            left.get_grid_square(lx, ly, z),
                            right.get_grid_square(lx, ly, z),
                        );
                        if a != b {
                            let (x, y) = (key.0 * 8 + lx, key.1 * 8 + ly);
                            assert_eq!(
                                a.map(|sq| sq.vision_matrix),
                                b.map(|sq| sq.vision_matrix),
                                "vision matrix at ({x},{y},{z})"
                            );
                            assert_eq!(
                                a.map(|sq| sq.collide_matrix),
                                b.map(|sq| sq.collide_matrix),
                                "collision matrix at ({x},{y},{z})"
                            );
                            assert_eq!(
                                a.map(|sq| sq.objects.len()),
                                b.map(|sq| sq.objects.len()),
                                "object count at ({x},{y},{z})"
                            );
                            if let (Some(a), Some(b)) = (a, b) {
                                for (object_index, (a_obj, b_obj)) in
                                    a.objects.iter().zip(&b.objects).enumerate()
                                {
                                    assert_eq!(
                                        a_obj, b_obj,
                                        "native object {object_index} at ({x},{y},{z})"
                                    );
                                }
                            }
                            panic!("native grid square metadata differs at ({x},{y},{z}); inspect properties, path, roof and dirty flags");
                        }
                    }
                }
                panic!("native chunk {key:?}: min/max level or non-square metadata differs");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod player_terrain_tests {
    use super::*;
    #[test]
    fn floor_rules_follow_original_sprite_predicates() {
        assert_eq!(player_floor_flags("blends_natural_01_5"), (true, true));
        assert_eq!(player_floor_flags("blends_natural_01_8"), (true, false));
        assert_eq!(
            player_floor_flags("floors_exterior_natural_01_24"),
            (true, false)
        );
        assert_eq!(
            player_floor_flags("floors_interior_tilesandwood_01_0"),
            (false, false)
        );
        assert_eq!(player_floor_flags(""), (false, false));
    }
}

#[cfg(test)]
mod low_fence_tests {
    use super::*;
    use zomboid_engine::zombie::iso::{
        iso_object::{IsoDoor, IsoObject},
        sprite::iso_sprite_manager::IsoSpriteManager,
    };
    use IsoDirections as D;
    use IsoFlagType as F;

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_ordinary_window_fixture() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT"))?,
        );
        let scene = load_streaming(&root, None, 8306.85, 11686.85, 4, false)?;
        let fixture = scene
            .find_window_fixture()
            .ok_or_else(|| anyhow!("no supported resident window"))?;
        eprintln!("ordinary real window fixture: {fixture:?}");
        Ok(())
    }

    /// Actual Java doContextWindow selects ToggleWindow and ToggleWindow
    /// opens these authored windows despite furniture on the landing side.
    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_window_toggle_with_obstructed_landing() -> Result<()> {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        for (center, cases) in [
            (
                (8285.5, 11696.5),
                vec![
                    (
                        (8277, 11696, 0),
                        D::N,
                        (8277, 11696, 0),
                        3,
                        "fixtures_windows_01_1",
                        "fixtures_windows_01_3",
                        (8277, 11693, 0),
                    ),
                    (
                        (8278, 11696, 0),
                        D::N,
                        (8278, 11696, 0),
                        2,
                        "fixtures_windows_01_1",
                        "fixtures_windows_01_3",
                        (8278, 11693, 0),
                    ),
                    (
                        (8303, 11699, 0),
                        D::N,
                        (8303, 11699, 0),
                        2,
                        "fixtures_windows_01_25",
                        "fixtures_windows_01_27",
                        (8303, 11696, 0),
                    ),
                    (
                        (8302, 11687, 0),
                        D::S,
                        (8302, 11688, 0),
                        2,
                        "fixtures_windows_01_17",
                        "fixtures_windows_01_19",
                        (8302, 11689, 0),
                    ),
                ],
            ),
            (
                (8130.5, 11670.5),
                vec![
                    (
                        (8130, 11661, 0),
                        D::S,
                        (8130, 11662, 0),
                        2,
                        "fixtures_windows_01_17",
                        "fixtures_windows_01_19",
                        (8130, 11663, 0),
                    ),
                    (
                        (8115, 11681, 0),
                        D::E,
                        (8116, 11681, 0),
                        2,
                        "fixtures_windows_01_24",
                        "fixtures_windows_01_26",
                        (8118, 11681, 0),
                    ),
                ],
            ),
        ] {
            let mut scene = load_streaming(&root, None, center.0, center.1, 4, false)?;
            for (start, dir, owner, index, closed, open, original_end) in cases {
                let st = scene.state.as_ref().unwrap();
                let end = (start.0 + dir.dx(), start.1 + dir.dy(), start.2);
                let dest = st.get_grid_square(end.0, end.1, end.2).unwrap();
                assert!(dest.has(F::solidtrans));
                let pos = Mover {
                    x: start.0 as f32 + 0.5,
                    y: start.1 as f32 + 0.5,
                    z: start.2 as f32,
                };
                let target = scene
                    .player_window_context(pos, dir)
                    .map_err(anyhow::Error::msg)?
                    .ok_or_else(|| anyhow!("ordinary contextual window absent"))?;
                assert_eq!((target.square, target.object_index), (owner, index));
                assert!(!target.open && !target.perma_locked && !target.smashed);
                assert_eq!(
                    scene
                        .window_in_direction(start, dir)
                        .map_err(anyhow::Error::msg)?,
                    Some(target)
                );
                assert_eq!(
                    st.world
                        .sprites
                        .sprite(
                            st.get_grid_square(owner.0, owner.1, owner.2)
                                .unwrap()
                                .objects[index]
                                .sprite
                                .unwrap()
                        )
                        .name
                        .as_deref(),
                    Some(closed)
                );
                // furniture on the other side stops neither the blow nor the planks
                scene
                    .window_smash_spawns_glass(target)
                    .map_err(anyhow::Error::msg)?;
                scene
                    .validate_window_mutation(target, M::Barricade { plank_health: 1000 })
                    .map_err(anyhow::Error::msg)?;
                scene
                    .validate_window_mutation(target, M::Toggle { open: true })
                    .map_err(anyhow::Error::msg)?;
                // Apply the successful animation event; the lock RNG is separate.
                scene
                    .mutate_window_unrebuilt(target, M::Toggle { open: true })
                    .map_err(anyhow::Error::msg)?;
                let opened = scene.observe_window(target).map_err(anyhow::Error::msg)?;
                assert!(target.mutation_observed(M::Toggle { open: true }, opened));
                assert!(opened.open && !opened.locked);
                // Independent original WindowPositionProbe measurements, using
                // ClimbThroughWindowState.getClimbThroughWindowPositioningParams.
                assert_eq!(
                    scene
                        .window_climb_positioning(opened)
                        .map_err(anyhow::Error::msg)?,
                    ((start, original_end), true),
                    "{owner:?} #{index}"
                );
                eprintln!(
                    "POSITION {owner:?} can=true counter=true start={start:?} end={original_end:?}"
                );
                let st = scene.state.as_ref().unwrap();
                assert_eq!(
                    st.world
                        .sprites
                        .sprite(
                            st.get_grid_square(owner.0, owner.1, owner.2)
                                .unwrap()
                                .objects[index]
                                .sprite
                                .unwrap()
                        )
                        .name
                        .as_deref(),
                    Some(open)
                );
                scene
                    .mutate_window_unrebuilt(opened, M::Toggle { open: false })
                    .map_err(anyhow::Error::msg)?;
                let closed_again = scene.observe_window(opened).map_err(anyhow::Error::msg)?;
                assert!(opened.mutation_observed(M::Toggle { open: false }, closed_again));
                assert!(scene.window_climb_positioning(closed_again).is_err());
                eprintln!("WINDOW GEOMETRY {owner:?} #{index}: stationary toggle OK");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_reported_door_interactions() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        for (center, radius, cases) in [
            (
                (8284.5, 11658.5),
                6,
                vec![
                    (
                        (8287, 11660, 0),
                        3,
                        [DoorOutcome::Toggle, DoorOutcome::Toggle],
                    ),
                    (
                        (8251, 11670, 0),
                        3,
                        [DoorOutcome::Locked, DoorOutcome::Toggle],
                    ),
                ],
            ),
            (
                (8139.5, 11664.5),
                2,
                vec![
                    (
                        (8136, 11670, 0),
                        2,
                        [DoorOutcome::Locked, DoorOutcome::Toggle],
                    ),
                    (
                        (8135, 11670, 0),
                        3,
                        [DoorOutcome::Locked, DoorOutcome::Toggle],
                    ),
                ],
            ),
        ] {
            let mut scene = load_streaming(&root, None, center.0, center.1, radius, false)?;
            for (p, index, expected) in cases {
                // IsoDoor's constructor draws the lock: the case sets the one it is about
                if expected.contains(&DoorOutcome::Locked) {
                    let st = scene.state.as_mut().unwrap();
                    let owner = st.square_mut(p.0, p.1, p.2).unwrap();
                    if let ObjectKind::IsoDoor(d) = &mut owner.objects[index].kind {
                        d.locked = true;
                        d.locked_by_key = false;
                    }
                }
                let st = scene.state.as_ref().unwrap();
                let owner = st.get_grid_square(p.0, p.1, p.2).unwrap();
                let obj = &owner.objects[index];
                let ObjectKind::IsoDoor(d) = &obj.kind else {
                    panic!("expected door {p:?} #{index}");
                };
                let dir = if d.north { D::N } else { D::W };
                let other = (p.0 + dir.dx(), p.1 + dir.dy(), p.2);
                let name = st.world.sprites.sprite(obj.sprite.unwrap()).name.clone();
                let mut targets = Vec::new();
                for ((start, face), expected) in
                    [(p, dir), (other, dir.rot180())].into_iter().zip(expected)
                {
                    let t = scene
                        .door_in_direction(start, face)
                        .map_err(anyhow::Error::msg)?
                        .ok_or_else(|| {
                            anyhow!("reported door not selected: {p:?} #{index} from {start:?}")
                        })?;
                    assert_eq!((t.square, t.object_index), (p, index));
                    assert_eq!(t.outcome, expected, "reported door {p:?} from {start:?}");
                    let actor = st.get_grid_square(start.0, start.1, start.2).unwrap();
                    eprintln!("DOOR {p:?} #{index} {name:?} from {start:?} exterior={} lock={}/{} outcome={:?}",actor.has(F::exterior),t.locked,t.locked_by_key,t.outcome);
                    targets.push(t);
                }
                // Exercise denied approaches before the successful approach can
                // unlock the same door. Recheck the actual object after each.
                targets.sort_by_key(|t| t.outcome == DoorOutcome::Toggle);
                for t in targets {
                    let current = scene
                        .door_in_direction(t.start, t.direction)
                        .map_err(anyhow::Error::msg)?;
                    if current != Some(t) {
                        continue;
                    }
                    let changed = scene
                        .toggle_door_target_unrebuilt(t)
                        .map_err(anyhow::Error::msg)?;
                    assert_eq!(changed, t.outcome == DoorOutcome::Toggle);
                    let st = scene.state.as_ref().unwrap();
                    let obj = &st.get_grid_square(p.0, p.1, p.2).unwrap().objects[index];
                    let ObjectKind::IsoDoor(d) = &obj.kind else {
                        panic!("door replaced");
                    };
                    assert_eq!(
                        d.open,
                        if t.outcome == DoorOutcome::Toggle {
                            !t.open
                        } else {
                            t.open
                        }
                    );
                    if t.outcome == DoorOutcome::Toggle {
                        assert!(!d.locked && !d.locked_by_key);
                        assert_eq!(
                            obj.sprite,
                            if d.open {
                                d.open_sprite
                            } else {
                                d.closed_sprite
                            }
                        );
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_reported_door_stream_publication() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let mut worker = load_streaming(&root, None, 8139.5, 11664.5, 2, false)?;
        let mut main = load_streaming(&root, None, 8139.5, 11664.5, 2, false)?;
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            true,
        )?)?;
        let outside = (8136, 11670, 0);
        let inside = (8136, 11669, 0);
        let locked = main
            .door_in_direction(outside, D::N)
            .map_err(anyhow::Error::msg)?
            .unwrap();
        assert_eq!(locked.outcome, DoorOutcome::Locked);
        assert!(!worker
            .toggle_door_target_unrebuilt(locked)
            .map_err(anyhow::Error::msg)?);
        assert!(main.test_collide_adjacent(inside, 0, 1, 0));
        let target = main
            .door_in_direction(inside, D::S)
            .map_err(anyhow::Error::msg)?
            .unwrap();
        assert_eq!(target.outcome, DoorOutcome::Toggle);
        assert!(worker
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        // Foreground collision changes only when the worker's publication is accepted.
        assert!(main.test_collide_adjacent(inside, 0, 1, 0));
        main.accept_stream_snapshot(worker.stream_snapshot(
            &mut cache,
            StreamReport::default(),
            false,
        )?)?;
        for scene in [&worker, &main] {
            let obj = &scene
                .state
                .as_ref()
                .unwrap()
                .get_grid_square(outside.0, outside.1, 0)
                .unwrap()
                .objects[2];
            let ObjectKind::IsoDoor(d) = &obj.kind else {
                panic!("door replaced");
            };
            assert!(d.open && !d.locked && !d.locked_by_key);
            assert_eq!(obj.sprite, d.open_sprite);
            assert!(!scene.test_collide_adjacent(inside, 0, 1, 0));
        }
        Ok(())
    }

    /// Actual MoverCollideProbe paths through authored furniture. Chairs with
    /// only bed/BlocksPlacement must not become whole-square obstacles.
    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_authored_furniture_movement() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        for (center, cases) in [
            (
                (8300.5, 11690.5),
                vec![
                    (
                        (8306, 11689, 0),
                        "furniture_seating_indoor_01_48",
                        false,
                        (8305, 11689, 0),
                        (1, 0),
                        true,
                    ),
                    (
                        (8303, 11688, 0),
                        "furniture_seating_indoor_02_49",
                        true,
                        (8303, 11689, 0),
                        (0, -1),
                        false,
                    ),
                    (
                        (8302, 11688, 0),
                        "furniture_seating_indoor_02_48",
                        true,
                        (8302, 11689, 0),
                        (0, -1),
                        true,
                    ),
                    (
                        (8283, 11692, 0),
                        "furniture_seating_indoor_02_23",
                        true,
                        (8282, 11692, 0),
                        (1, 0),
                        false,
                    ),
                ],
            ),
            (
                (8139.5, 11664.5),
                vec![
                    (
                        (8132, 11664, 0),
                        "furniture_seating_indoor_01_52",
                        false,
                        (8132, 11663, 0),
                        (0, 1),
                        true,
                    ),
                    (
                        (8130, 11664, 0),
                        "furniture_seating_indoor_01_53",
                        false,
                        (8130, 11663, 0),
                        (0, 1),
                        true,
                    ),
                    (
                        (8149, 11671, 0),
                        "furniture_seating_outdoor_01_3",
                        true,
                        (8150, 11671, 0),
                        (-1, 0),
                        false,
                    ),
                ],
            ),
        ] {
            let scene = load_streaming(&root, None, center.0, center.1, 3, false)?;
            let st = scene.state.as_ref().unwrap();
            for (to, name, solidtrans, from, (dx, dy), enter) in cases {
                let sq = st
                    .get_grid_square(to.0, to.1, to.2)
                    .expect("authored seat square");
                let sprite = sq
                    .objects
                    .iter()
                    .filter_map(|o| o.sprite)
                    .map(|r| st.world.sprites.sprite(r))
                    .find(|s| s.name.as_deref() == Some(name))
                    .expect("authored seat sprite");
                assert!(sprite.properties.has(F::bed));
                assert!(!sprite.properties.has(F::solid));
                assert_eq!(sprite.properties.has(F::solidtrans), solidtrans, "{name}");
                assert_eq!(sq.has(F::solidtrans), solidtrans, "square {to:?}");
                assert_eq!(
                    scene.test_collide_adjacent(from, dx, dy, 0),
                    !enter,
                    "{name}"
                );
                let mut m =
                    MovingObject::new(from.0 as f32 + 0.5, from.1 as f32 + 0.5, 0.0, Some(from));
                let mut entered = false;
                for _ in 0..20 {
                    m.lx = m.x;
                    m.ly = m.y;
                    m.nx = m.x + 0.07 * dx as f32;
                    m.ny = m.y + 0.07 * dy as f32;
                    scene.postupdate_for(&mut m, true);
                    entered |= m.current == Some(to);
                }
                assert_eq!(entered, enter, "player mover at {to:?}: {name}");
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_permanently_locked_fixed_window_fixture() -> Result<()> {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT"))?,
        );
        let mut scene = load_streaming(&root, None, 8139.5, 11664.5, 2, false)?;
        let coords = (8139, 11664, 0);
        let st = scene.state.as_ref().unwrap();
        let sq = st.get_grid_square(coords.0, coords.1, coords.2).unwrap();
        let ObjectKind::IsoWindow(w) = &sq.objects[2].kind else {
            panic!("expected original map window");
        };
        let sm = &st.world.sprites;
        let closed = w.closed_sprite.unwrap();
        assert_eq!(
            sm.sprite(closed).name.as_deref(),
            Some("fixtures_windows_wood_24")
        );
        assert_eq!(w.open_sprite, Some(closed));
        assert!(w.perma_locked && !w.open && !w.north);
        assert_eq!(
            sm.sprite(w.smashed_sprite.unwrap()).name.as_deref(),
            Some("fixtures_windows_wood_80")
        );
        assert_eq!(
            sm.sprite(w.glass_removed_sprite.unwrap()).name.as_deref(),
            Some("fixtures_windows_wood_112")
        );
        let target = scene
            .window_in_direction(coords, D::W)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow!("fixed window absent from contextual query"))?;
        assert_eq!((target.square, target.object_index), (coords, 2));
        assert_eq!(target.closed_sprite_id, target.open_sprite_id);
        assert!(target.perma_locked && !target.open);
        assert_eq!(
            scene.observe_window(target).map_err(anyhow::Error::msg)?,
            target
        );
        let reverse = scene
            .window_in_direction((8138, 11664, 0), D::E)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow!("fixed window absent from reverse query"))?;
        assert_eq!((reverse.square, reverse.object_index), (coords, 2));
        assert!(scene
            .validate_window_mutation(target, M::Toggle { open: true })
            .is_err());
        assert!(scene.toggle_window_unrebuilt(target).is_err());
        assert!(scene.break_window_lock_unrebuilt(target).is_err());
        let glass = scene
            .window_smash_spawns_glass(target)
            .map_err(anyhow::Error::msg)?
            .then_some(0);
        scene
            .validate_window_mutation(target, M::Smash { floor_glass: glass })
            .map_err(anyhow::Error::msg)?;
        scene
            .smash_window_unrebuilt(target, glass)
            .map_err(anyhow::Error::msg)?;
        let smashed = scene.observe_window(target).map_err(anyhow::Error::msg)?;
        assert!(smashed.smashed && !smashed.glass_removed && smashed.health == 0);
        scene
            .remove_window_glass_unrebuilt(smashed)
            .map_err(anyhow::Error::msg)?;
        let clear = scene.observe_window(target).map_err(anyhow::Error::msg)?;
        assert!(clear.smashed && clear.glass_removed);
        Ok(())
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_tall_wall_fixture() -> Result<()> {
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").map_err(|_| anyhow!("set DEADOXIDE_GAME_ROOT"))?,
        );
        let scene = load_streaming(&root, None, 8306.85, 11686.85, 4, false)?;
        let (pos, dir, span) = scene
            .find_tall_wall_fixture()
            .ok_or_else(|| anyhow!("no supported resident tall wall"))?;
        assert_eq!(
            scene
                .player_tall_wall_context(pos, dir)
                .map_err(anyhow::Error::msg)?,
            Some(span)
        );
        eprintln!("ordinary real tall wall fixture: {pos:?} {dir:?} {span:?}");
        Ok(())
    }

    pub(super) fn fixture() -> Scene {
        let mut sprites = IsoSpriteManager::new();
        let floor = sprites.add_sprite("test_floor");
        sprites.sprite_mut(floor).properties.set(F::solidfloor);
        sprites.sprite_mut(floor).tile_type = IsoObjectType::normal;
        let n = sprites.add_sprite("test_fence_n");
        let w = sprites.add_sprite("test_fence_w");
        for (r, hop, collide, wall_trans) in [
            (n, F::HoppableN, F::collideN, F::WallNTrans),
            (w, F::HoppableW, F::collideW, F::WallWTrans),
        ] {
            let s = sprites.sprite_mut(r);
            s.tile_type = IsoObjectType::wall;
            for f in [hop, collide, wall_trans] {
                s.properties.set(f);
            }
        }
        let mut chunk = IsoChunk::new(0, 0);
        for y in 1..=3 {
            for x in 1..=3 {
                let mut sq = IsoGridSquare::new(x, y, 0);
                sq.objects
                    .push(IsoObject::new(ObjectKind::IsoObject, Some(floor)));
                if (x, y) == (2, 2) {
                    sq.objects
                        .push(IsoObject::new(ObjectKind::IsoObject, Some(n)));
                    sq.objects
                        .push(IsoObject::new(ObjectKind::IsoObject, Some(w)));
                }
                sq.recalc_properties(&sprites);
                chunk.set_square(x, y, 0, Some(sq));
            }
        }
        chunk.set_loaded();
        let state = SceneState {
            world: IsoWorld {
                sprites,
                alias: Default::default(),
                tile_definitions: Default::default(),
                meta_grid: Default::default(),
                scripts: Default::default(),
                basement_placements: Vec::new(),
                log: Vec::new(),
            },
            chunks: vec![chunk],
            chunk_index: HashMap::from([((0, 0), 0)]),
            bounds: (0, 0, 0, 0),
            levels: (0, 0),
            missing: 0,
            loaded_from_save: 0,
            worldgen: None,
            stream: None,
            fixed_save: None,
            vehicle_obstruction: Default::default(),
            snow: Default::default(),
            puddles: Default::default(),
            vehicles: Vec::new(),
        };
        let mut collision = Collision::default();
        for y in 1..=3 {
            for x in 1..=3 {
                // Deliberately block every crossing: test only the traversal exception.
                collision.set_collide_matrix(x, y, 0, 0x7ffffff);
            }
        }
        Scene {
            atlas: Atlas {
                rgba: Vec::new(),
                width: 1,
                height: 1,
                layers: 1,
                sprites: HashMap::new(),
                append_cursor: (0, 0, 0, 0),
            },
            stream_alpha: None,
            instances: Vec::new(),
            level_ranges: Vec::new(),
            min_level: 0,
            unresolved: 0,
            collision,
            meta: Vec::new(),
            floor_pass: Vec::new(),
            depth_kind: Vec::new(),
            rooms: HashMap::new(),
            clear: [0.; 3],
            state: Some(state),
            presentations: HashMap::new(),
            presentation_bands: PresentationBands::default(),
            stream_touched: HashSet::new(),
            interaction_dirty: HashSet::new(),
            blood: blood::Blood::default(),
            iso_regions: None,
            iso_region_files: BTreeMap::new(),
            fbo_revision_clock: 0,
            fbo_revision_base: 0,
            fbo_chunk_revisions: HashMap::new(),
            pending_atlas_delta: AtlasDelta::default(),
            gpu_atlas_patches: Vec::new(),
            gpu_atlas_full: false,
        }
    }

    #[test]
    fn incremental_bands_preserve_painter_order_and_reuse_untouched_storage() {
        fn put(part: &mut ChunkPresentation, z: i32, x: i32, y: i32, id: f32) {
            part.levels.entry(z).or_default().push((
                Instance {
                    rect: [id, x as f32, y as f32, z as f32],
                    uv: [0.0; 4],
                    layer: id,
                },
                (x, y, z, id as i32),
                id as i32 % 2 == 0,
                if id as i32 % 2 == 0 {
                    SpriteDepthKind::Floor
                } else {
                    SpriteDepthKind::Default
                },
            ));
        }
        fn assert_reference(scene: &Scene) {
            let levels = scene.state.as_ref().unwrap().levels;
            let mut expected = Vec::new();
            let mut ranges = Vec::new();
            for z in levels.0..=levels.1 {
                ranges.push(expected.len() as u32);
                let mut sprites = Vec::new();
                for part in scene.presentations.values() {
                    if let Some(tiles) = part.levels.get(&z) {
                        sprites.extend_from_slice(tiles);
                    }
                }
                sprites.sort_by_key(|&(_, (x, y, ..), ..)| (y, x));
                expected.extend(sprites);
            }
            ranges.push(expected.len() as u32);
            assert_eq!(scene.level_ranges, ranges);
            assert_eq!(scene.min_level, levels.0);
            assert_eq!(scene.instances.len(), expected.len());
            assert_eq!(scene.meta.len(), expected.len());
            assert_eq!(scene.floor_pass.len(), expected.len());
            assert_eq!(scene.depth_kind.len(), expected.len());
            for (i, &(instance, meta, floor, depth)) in expected.iter().enumerate() {
                assert_eq!(
                    bytemuck::bytes_of(&scene.instances[i]),
                    bytemuck::bytes_of(&instance)
                );
                assert_eq!(scene.meta[i], meta);
                assert_eq!(scene.floor_pass[i], floor);
                assert_eq!(scene.depth_kind[i], depth);
            }
        }
        let mut scene = fixture();
        scene.state.as_mut().unwrap().levels = (-1, 1);
        let mut a = ChunkPresentation::default();
        put(&mut a, 0, -8, -8, 1.0);
        put(&mut a, 0, -8, -7, 3.0);
        let mut b = ChunkPresentation::default();
        put(&mut b, 0, 0, -8, 2.0);
        put(&mut b, 0, 0, -7, 4.0);
        put(&mut b, 0, 0, -7, 5.0); // preserve sprite order within a square
        let mut c = ChunkPresentation::default();
        put(&mut c, 0, 0, 0, 6.0);
        put(&mut c, 1, 0, 0, 7.0);
        scene.presentations.extend(
            [((-1, -1), a), ((0, -1), b), ((0, 0), c)].map(|(key, part)| (key, Arc::new(part))),
        );
        scene.compose_stream_instances(&HashSet::new(), &HashSet::new());
        assert_reference(&scene);
        assert_eq!(
            scene.instances.iter().map(|i| i.layer).collect::<Vec<_>>(),
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
        );
        let untouched = scene.presentation_bands.ordered[&(0, 0)].instances.as_ptr();
        let full_ptr = scene.instances.as_ptr();
        let offsets = scene.presentation_bands.offsets.clone();
        // Equal-sized mutation patches only one dirty band.
        Arc::make_mut(scene.presentations.get_mut(&(-1, -1)).unwrap())
            .levels
            .get_mut(&0)
            .unwrap()[0]
            .0
            .layer = 11.0;
        scene.compose_stream_instances(&HashSet::from([(-1, -1)]), &HashSet::from([(-1, -1)]));
        assert_reference(&scene);
        assert_eq!(scene.instances.as_ptr(), full_ptr);
        assert_eq!(scene.presentation_bands.offsets, offsets);
        assert_eq!(
            scene.presentation_bands.ordered[&(0, 0)].instances.as_ptr(),
            untouched
        );
        // Removal and changed sprite counts shift later offsets; no
        // unchanged band is rebuilt or reordered.
        scene.presentations.remove(&(-1, -1));
        put(
            Arc::make_mut(scene.presentations.get_mut(&(0, -1)).unwrap()),
            -1,
            0,
            -8,
            8.0,
        );
        scene.compose_stream_instances(
            &HashSet::from([(-1, -1), (0, -1)]),
            &HashSet::from([(-1, -1), (0, -1)]),
        );
        assert_reference(&scene);
        assert_eq!(
            scene.presentation_bands.ordered[&(0, 0)].instances.as_ptr(),
            untouched
        );
        scene.state.as_mut().unwrap().levels = (0, 0);
        scene.compose_stream_instances(&HashSet::new(), &HashSet::new());
        assert_reference(&scene);
        // A filtered or otherwise invalidated flat layout must be restored
        // even if the next snapshot has no dirty chunk.
        scene.instances.clear();
        scene.meta.clear();
        scene.floor_pass.clear();
        scene.depth_kind.clear();
        scene.presentation_bands.flat_levels = None;
        scene.compose_stream_instances(&HashSet::new(), &HashSet::new());
        assert_reference(&scene);
    }

    fn tall_fixture(north: bool) -> Scene {
        let mut scene = fixture();
        let st = scene.state.as_mut().expect("fixture state");
        let wall = st.world.sprites.add_sprite("test_tall_wall");
        let sprite = st.world.sprites.sprite_mut(wall);
        sprite.tile_type = IsoObjectType::wall;
        sprite
            .properties
            .set(if north { F::collideN } else { F::collideW });
        sprite
            .properties
            .set(if north { F::WallNTrans } else { F::WallWTrans });
        // TallHoppable is not required by canClimbOverWall.
        let sq = st.chunks[0]
            .get_grid_square_mut(2, 2, 0)
            .expect("fixture square");
        sq.objects.truncate(1);
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(wall)));
        sq.recalc_properties(&st.world.sprites);
        scene
    }

    #[test]
    fn tall_wall_uses_original_edge_owner_in_all_four_directions() {
        for (north, dir, other) in [(true, D::N, (2, 1, 0)), (false, D::W, (1, 2, 0))] {
            let scene = tall_fixture(north);
            let center = (2, 2, 0);
            assert_eq!(
                scene.tall_wall_in_direction(center, dir).unwrap(),
                Some((center, other))
            );
            assert_eq!(
                scene.tall_wall_in_direction(other, dir.rot180()).unwrap(),
                Some((other, center))
            );
            assert_eq!(scene.tall_wall_in_direction(center, D::NW).unwrap(), None);
            // one loaded from a save, with a second wall object on the same edge
            let mut saved = tall_fixture(north);
            let sq = saved.state.as_mut().and_then(|st| st.square_mut(2, 2, 0));
            let objects = &mut sq.expect("fixture square").objects;
            let mut again = objects[1].clone();
            again.save = Some(Default::default());
            objects.push(again);
            assert_eq!(
                saved.tall_wall_in_direction(center, dir).unwrap(),
                Some((center, other))
            );
            assert_eq!(
                scene
                    .player_tall_wall_context(
                        Mover {
                            x: 2.5,
                            y: 2.5,
                            z: 0.
                        },
                        dir
                    )
                    .unwrap(),
                Some((center, other))
            );
            assert!(scene.find_tall_wall_fixture().is_some());
        }
    }

    #[test]
    fn tall_wall_rejects_roof_building_cantclimb_and_above_collision() {
        let mut scene = tall_fixture(true);
        let start = (2, 2, 0);
        let query = |s: &Scene| s.tall_wall_in_direction(start, D::N).unwrap();
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 1, 0)
            .unwrap()
            .have_roof = true;
        assert_eq!(query(&scene), None);
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 1, 0)
            .unwrap()
            .have_roof = false;
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 2, 0)
            .unwrap()
            .room_id = 0;
        assert_eq!(query(&scene), None);
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 2, 0)
            .unwrap()
            .room_id = -1;
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 2, 0)
            .unwrap()
            .properties
            .set(F::CantClimb);
        assert_eq!(query(&scene), None);
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 2, 0)
            .unwrap()
            .properties
            .unset(F::CantClimb);
        let mut above = IsoGridSquare::new(2, 2, 1);
        above.properties.set(F::collideN);
        scene.state.as_mut().unwrap().chunks[0].set_square(2, 2, 1, Some(above));
        assert_eq!(query(&scene), None);
        scene.state.as_mut().unwrap().chunks[0].set_square(2, 2, 1, None);
        assert_eq!(query(&scene), Some((start, (2, 1, 0))));
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 1, 0)
            .unwrap()
            .properties
            .set(F::water);
        assert_eq!(query(&scene), None);
    }

    #[test]
    fn sheet_rope_column_requires_every_segment_and_resident_endpoint() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        st.square_mut(2, 2, 0)
            .unwrap()
            .properties
            .set(F::climbSheetN);
        for z in 1..=2 {
            let mut sq = IsoGridSquare::new(2, 2, z);
            sq.properties.set(if z == 2 {
                F::climbSheetTopN
            } else {
                F::climbSheetN
            });
            st.chunks[0].set_square(2, 2, z, Some(sq));
        }
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 0), true), Some((2, 2, 2)));
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 2), false), Some((2, 2, 0)));
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 0), false), None);
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 2, 1)
            .unwrap()
            .properties
            .set(F::solidfloor);
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 0), true), None);
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 2), false), Some((2, 2, 1)));
        scene.state.as_mut().unwrap().chunks[0].set_square(2, 2, 1, None);
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 0), true), None);
        assert_eq!(scene.sheet_rope_endpoint((2, 2, 2), false), None);
    }

    // Synthetic resident geometry, using the directional flags authored on
    // crafted_01_5 (top S), crafted_01_13 (segment S), crafted_01_1
    // (anchor N). No claim of installed map ropes.
    fn rope_fixture(window: bool) -> Scene {
        let mut scene = if window {
            window_fixture(true)
        } else {
            fixture()
        };
        let st = scene.state.as_mut().unwrap();
        let floor = st.world.sprites.get_sprite("test_floor");
        let segment = st.world.sprites.add_sprite("crafted_01_13");
        st.world
            .sprites
            .sprite_mut(segment)
            .properties
            .set(F::climbSheetS);
        let top_sprite = st.world.sprites.add_sprite("crafted_01_5");
        st.world
            .sprites
            .sprite_mut(top_sprite)
            .properties
            .set(F::climbSheetTopS);
        let anchor = st.world.sprites.add_sprite("crafted_01_1");
        st.world
            .sprites
            .sprite_mut(anchor)
            .properties
            .set(F::climbSheetTopN);
        let mut top = IsoGridSquare::new(2, 1, 2);
        top.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(top_sprite)));
        top.recalc_properties(&st.world.sprites);
        st.chunks[0].set_square(2, 1, 2, Some(top));
        let mut middle = IsoGridSquare::new(2, 1, 1);
        middle
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(segment)));
        middle.recalc_properties(&st.world.sprites);
        st.chunks[0].set_square(2, 1, 1, Some(middle));
        let bottom = st.chunks[0].get_grid_square_mut(2, 1, 0).unwrap();
        bottom
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(segment)));
        bottom.recalc_properties(&st.world.sprites);
        let mut upper_floor = IsoGridSquare::new(2, 2, 2);
        upper_floor
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(floor)));
        let mut edge = st.get_grid_square(2, 2, 0).unwrap().objects[1].clone();
        if let ObjectKind::IsoWindow(w) = &mut edge.kind {
            w.open = true;
            edge.sprite = w.open_sprite;
        }
        upper_floor.objects.push(edge);
        upper_floor
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(anchor)));
        upper_floor.recalc_properties(&st.world.sprites);
        st.chunks[0].set_square(2, 2, 2, Some(upper_floor));
        scene
    }

    #[test]
    fn rope_context_uses_actual_top_exit_and_horizontal_entry() {
        for window in [false, true] {
            let scene = rope_fixture(window);
            let bottom = (2, 1, 0);
            let top = (2, 1, 2);
            let floor = (2, 2, 2);
            let start = Mover {
                x: 2.5,
                y: 1.5,
                z: 0.,
            };
            let (target, entry, up) = scene
                .player_rope_context(start, D::S, 0.1)
                .unwrap()
                .unwrap();
            assert_eq!(
                (target.bottom, target.top, target.direction),
                (bottom, top, D::S)
            );
            assert_eq!(entry, RopeEntry::Direct);
            assert!(up);
            assert_eq!(scene.find_rope_fixture(), Some(target));
            assert_eq!(
                scene.rope_transition_span(target, target.exit).unwrap(),
                (top, floor)
            );
            let upper = Mover {
                x: 2.5,
                y: 2.5,
                z: 2.,
            };
            assert_eq!(scene.player_rope_context(upper, D::N, 0.1).unwrap(), None);
            let (down_target, entry, up) = scene
                .player_rope_context(upper, D::N, 0.5)
                .unwrap()
                .unwrap();
            assert_eq!(down_target, target);
            assert!(!up);
            match entry {
                RopeEntry::Window(w) if window => assert_eq!(
                    scene
                        .rope_transition_span(target, RopeTransition::Window(w))
                        .unwrap(),
                    (floor, top)
                ),
                RopeEntry::Fence(s) if !window => assert_eq!(
                    scene
                        .rope_transition_span(target, RopeTransition::Fence(s))
                        .unwrap(),
                    (floor, top)
                ),
                _ => panic!("wrong rope entry"),
            }
            let at_top = Mover {
                x: 2.5,
                y: 1.5,
                z: 2.,
            };
            assert_eq!(scene.rope_direct_descent(at_top).unwrap(), Some(target));
            assert_eq!(scene.rope_direct_descent(upper).unwrap(), None);
            assert_eq!(scene.player_rope_context(at_top, D::S, 0.5).unwrap(), None);
        }
    }

    #[test]
    fn rope_motion_never_crosses_column_or_missing_segment() {
        let mut scene = rope_fixture(false);
        let target = scene.rope_target_from_top((2, 1, 2)).unwrap().unwrap();
        let mut mover = MovingObject::new(2.5, 1.5, 0., Some((2, 1, 0)));
        scene
            .rope_move(
                &mut mover,
                target,
                Mover {
                    x: 2.4,
                    y: 1.6,
                    z: 1.25,
                },
            )
            .unwrap();
        assert_eq!(mover.current, Some((2, 1, 1)));
        assert_eq!(mover.z, 1.25);
        assert!(scene
            .rope_move(
                &mut mover,
                target,
                Mover {
                    x: 2.5,
                    y: 2.5,
                    z: 2.
                }
            )
            .is_err());
        assert!(scene
            .rope_move(
                &mut mover,
                target,
                Mover {
                    x: 2.5,
                    y: 1.5,
                    z: 2.1
                }
            )
            .is_err());
        assert_eq!((mover.x, mover.y, mover.z), (2.4, 1.6, 1.25));
        scene.state.as_mut().unwrap().chunks[0].set_square(2, 1, 1, None);
        assert!(scene
            .rope_move(
                &mut mover,
                target,
                Mover {
                    x: 2.5,
                    y: 1.5,
                    z: 2.
                }
            )
            .is_err());
        assert!(scene.rope_target_from_top((2, 1, 2)).unwrap().is_none());
    }

    #[test]
    fn auto_vault_requires_actual_matching_contact() {
        let scene = fixture();
        let mut mover = MovingObject::new(2.5, 2.5, 0., Some((2, 2, 0)));
        assert_eq!(scene.player_auto_vault_span(&mover, D::N), None);
        mover.collided_n = true;
        assert_eq!(
            scene.player_auto_vault_span(&mover, D::NE),
            Some(((2, 2, 0), (2, 1, 0)))
        );
        assert_eq!(scene.player_auto_vault_span(&mover, D::S), None);
        mover.collided_w = true;
        assert_eq!(scene.player_auto_vault_span(&mover, D::NW), None);
        mover.collided_n = false;
        assert_eq!(
            scene.player_auto_vault_span(&mover, D::W),
            Some(((2, 2, 0), (1, 2, 0)))
        );
    }

    #[test]
    fn character_separation_uses_original_one_eighth_penetration() {
        use crate::sim::Zombie;
        let scene = fixture();
        let p = Mover {
            x: 1.25,
            y: 1.5,
            z: 0.0,
        };
        let mut zombies = [Zombie::new(1.75, 1.5, 0, 0.0)];
        zombies[0].pending_move = Some([0.0, 0.0]);
        let result = scene
            .separate_player_zombies(p, [0.1, 0.0], &mut zombies, true)
            .unwrap();
        assert_eq!(result.contacts.len(), 1);
        assert_eq!(result.contacts[0].zombie_index, 0);
        // Proposed centres 1.35/1.75: distance .4, width sum .54.
        // Player separates .14/8, then zombie separates the remaining
        // .1225/8 against the already-adjusted player next position.
        assert!((result.contacts[0].distance - 0.4).abs() < 1e-6);
        assert!((result.delta[0] - 0.0825).abs() < 1e-6);
        assert!((zombies[0].pending_move.unwrap()[0] - 0.0153125).abs() < 1e-6);
        assert_eq!(result.delta[1], 0.0);
        assert_eq!(zombies[0].pending_move.unwrap()[1], 0.0);
        // The original zero-vector normalization never fabricates a direction.
        zombies[0] = Zombie::new(p.x, p.y, 0, 0.0);
        zombies[0].pending_move = Some([0.0, 0.0]);
        let result = scene
            .separate_player_zombies(p, [0.0, 0.0], &mut zombies, true)
            .unwrap();
        assert_eq!(result.contacts[0].distance, 0.0);
        assert_eq!(result.delta, [0.0, 0.0]);
        assert_eq!(zombies[0].pending_move, Some([0.0, 0.0]));
    }

    #[test]
    fn character_separation_matches_original_probe_bits() {
        use crate::sim::Zombie;
        let scene = fixture();
        // Actual IsoPlayer.separate / IsoZombie.separate results from
        // PlayerSeparationProbe.java (Build 42.21.0), not derived expectations.
        let cases = [
            (
                [1.25, 1.5, 1.75, 1.5, 0.1, 0.0, 0.0, 0.0],
                [0x3faa8f5c, 0x3fc00000, 0x3fe1f5c3, 0x3fc00000],
            ),
            (
                [1.25, 1.5, 1.25, 1.5, 0.0, 0.0, 0.0, 0.0],
                [0x3fa00000, 0x3fc00000, 0x3fa00000, 0x3fc00000],
            ),
            (
                [1.1, 1.1, 1.8, 1.8, 0.0, 0.0, 0.0, 0.0],
                [0x3f8ccccd, 0x3f8ccccd, 0x3fe66666, 0x3fe66666],
            ),
            (
                [1.25, 1.25, 1.5, 1.5, 0.02, 0.03, -0.02, 0.0],
                [0x3f9ff44c, 0x3fa11c36, 0x3fbfb852, 0x3fc26379],
            ),
        ];
        for (c, expected) in cases {
            let p = Mover {
                x: c[0],
                y: c[1],
                z: 0.0,
            };
            let mut zombies = [Zombie::new(c[2], c[3], 0, 0.0)];
            zombies[0].pending_move = Some([c[6], c[7]]);
            let r = scene
                .separate_player_zombies(p, [c[4], c[5]], &mut zombies, true)
                .unwrap();
            let z = zombies[0].pending_move.unwrap();
            assert_eq!(
                [
                    (p.x + r.delta[0]).to_bits(),
                    (p.y + r.delta[1]).to_bits(),
                    (c[2] + z[0]).to_bits(),
                    (c[3] + z[1]).to_bits()
                ],
                expected
            );
        }
    }

    #[test]
    fn wall_contact_uses_real_wall_and_door_identity() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        let wall = st.world.sprites.add_sprite("test_wall_n");
        st.world.sprites.sprite_mut(wall).properties.set(F::WallN);
        st.world
            .sprites
            .sprite_mut(wall)
            .properties
            .set(F::collideN);
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        sq.objects.truncate(1);
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(wall)));
        sq.recalc_properties(&st.world.sprites);
        let mut m = MovingObject::new(2.5, 2.25, 0.0, Some((2, 2, 0)));
        m.ny -= 0.35;
        scene.postupdate_for(&mut m, true);
        let c = scene.player_wall_contact(&m, D::N);
        assert!(c.valid(D::N));
        assert!(!c.valid(D::NE));
        assert_eq!(c.door_north, None);
        let st = scene.state.as_mut().unwrap();
        let door = st.world.sprites.add_sprite("test_door_n");
        st.world
            .sprites
            .sprite_mut(door)
            .properties
            .set(F::collideN);
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        sq.objects.truncate(1);
        let mut o = IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                north: true,
                open: false,
                ..Default::default()
            }),
            Some(door),
        );
        o.special = true;
        sq.objects.push(o);
        sq.recalc_properties(&st.world.sprites);
        let mut m = MovingObject::new(2.5, 2.25, 0.0, Some((2, 2, 0)));
        m.ny -= 0.35;
        scene.postupdate_for(&mut m, true);
        let c = scene.player_wall_contact(&m, D::N);
        assert_eq!(c.door_north, Some(true));
        assert!(c.valid(D::N));
        let mut m = MovingObject::new(1.5, 2.25, 0.0, Some((1, 2, 0)));
        m.ny -= 0.35;
        scene.postupdate_for(&mut m, true);
        assert!(!scene.player_wall_contact(&m, D::N).valid(D::N));
    }

    #[test]
    fn character_separation_respects_walls_levels_and_pushability() {
        use crate::sim::Zombie;
        let scene = fixture();
        let p = Mover {
            x: 2.1,
            y: 2.1,
            z: 0.0,
        };
        let mut zombies = [
            Zombie::new(2.1, 1.9, 0, 0.0),
            Zombie::new(2.1, 2.2, 1, 0.0),
            Zombie::new(2.2, 2.1, 0, 0.0),
        ];
        for z in &mut zombies {
            z.pending_move = Some([0.0, 0.0]);
        }
        // Fixture's north fence is a collideN edge, not a character contact.
        // The different-level zombie is also not a contact.
        let result = scene
            .separate_player_zombies(p, [0.0, 0.0], &mut zombies, true)
            .unwrap();
        assert_eq!(
            result
                .contacts
                .iter()
                .map(|c| c.zombie_index)
                .collect::<Vec<_>>(),
            vec![2]
        );
        assert!(result.delta[0] < 0.0);
        assert_eq!(zombies[0].pending_move, Some([0.0, 0.0]));
        assert_eq!(zombies[1].pending_move, Some([0.0, 0.0]));
        zombies[2].pending_move = Some([0.0, 0.0]);
        let result = scene
            .separate_player_zombies(p, [0.0, 0.0], &mut zombies, false)
            .unwrap();
        assert!(result.contacts.is_empty());
        assert_eq!(result.delta, [0.0, 0.0]);
        assert!(zombies[2].pending_move.unwrap()[0] > 0.0);
    }

    #[test]
    fn falling_floor_sample_scans_resident_air_and_basement() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        let floor = st.world.sprites.get_sprite("test_floor");
        let ch = &mut st.chunks[0];
        // Air squares on floors 1/2, actual ground at z=0.
        ch.set_square(1, 1, 1, Some(IsoGridSquare::new(1, 1, 1)));
        ch.set_square(1, 1, 2, Some(IsoGridSquare::new(1, 1, 2)));
        let mut basement = IsoGridSquare::new(3, 3, -2);
        basement
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(floor)));
        basement.recalc_properties(&st.world.sprites);
        ch.set_square(3, 3, -2, Some(basement));
        ch.set_square(3, 3, -1, Some(IsoGridSquare::new(3, 3, -1)));
        ch.set_square(3, 3, 0, Some(IsoGridSquare::new(3, 3, 0)));
        let s = scene
            .player_floor_sample(Mover {
                x: 1.5,
                y: 1.5,
                z: 2.25,
            })
            .unwrap();
        assert_eq!(s.square, (1, 1, 2));
        assert_eq!(s.floor_square, (1, 1, 0));
        assert_eq!(s.floor_z, 0.0);
        assert_eq!(s.height_above_floor, 2.25);
        assert_eq!(s.min_floor_z, -2);
        assert_eq!(s.surface, FloorSurface::SolidFloor);
        let s = scene
            .player_floor_sample(Mover {
                x: 3.5,
                y: 3.5,
                z: -0.25,
            })
            .unwrap();
        assert_eq!(s.square, (3, 3, -1));
        assert_eq!(s.floor_square, (3, 3, -2));
        assert_eq!(s.height_above_floor, 1.75);
        // Missing chunk / missing entire column must never produce floorZ=0.
        assert!(scene
            .player_floor_sample(Mover {
                x: 100.5,
                y: 100.5,
                z: 1.0
            })
            .is_err());
        assert!(scene
            .player_floor_sample(Mover {
                x: 7.5,
                y: 7.5,
                z: 1.0
            })
            .is_err());
        assert!(scene
            .player_floor_sample(Mover {
                x: f32::NAN,
                y: 1.5,
                z: 0.0
            })
            .is_err());
        let st = scene.state.as_mut().unwrap();
        st.chunks[0].set_square(4, 4, 1, Some(IsoGridSquare::new(4, 4, 1)));
        assert!(scene
            .player_floor_sample(Mover {
                x: 4.5,
                y: 4.5,
                z: 1.0
            })
            .is_err());
    }

    #[test]
    fn falling_floor_sample_uses_original_stair_apparent_z() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        let stair = st.world.sprites.add_sprite("test_stair");
        st.world.sprites.sprite_mut(stair).tile_type = IsoObjectType::stairsTN;
        let mut sq = IsoGridSquare::new(1, 1, 0);
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoObject, Some(stair)));
        sq.recalc_properties(&st.world.sprites);
        st.chunks[0].set_square(1, 1, 0, Some(sq));
        st.chunks[0].set_square(1, 1, 1, Some(IsoGridSquare::new(1, 1, 1)));
        let sample = scene
            .player_floor_sample(Mover {
                x: 1.5,
                y: 1.5,
                z: 1.25,
            })
            .unwrap();
        assert_eq!(sample.surface, FloorSurface::Stairs);
        assert_eq!(sample.floor_square, (1, 1, 0));
        let expected = 0.6666f32 + 0.1 + (1.0 - (0.6666f32 + 0.1)) * 0.5;
        assert_eq!(sample.floor_z, expected);
        assert_eq!(sample.height_above_floor, 1.25 - expected);
        let s = scene
            .player_floor_sample(Mover {
                x: 1.5,
                y: 1.5,
                z: 0.5,
            })
            .unwrap();
        // Original below-apparent current stair falls back to current.z.
        assert_eq!(s.floor_z, 0.0);
        assert_eq!(s.surface, FloorSurface::SolidFloor);
    }

    fn window_fixture(north: bool) -> Scene {
        use zomboid_engine::zombie::iso::iso_object::IsoWindow;
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        let closed = st.world.sprites.add_sprite_with_id("window_closed", 1001);
        let open = st.world.sprites.add_sprite_with_id("window_open", 1002);
        for (sprite, name) in [(closed, "window_closed"), (open, "window_open")] {
            let s = st.world.sprites.sprite_mut(sprite);
            s.name = Some(name.into());
            s.properties
                .set(if north { F::windowN } else { F::windowW });
            s.properties
                .set(if north { F::collideN } else { F::collideW });
        }
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        sq.objects.truncate(1);
        let mut window = IsoObject::new(
            ObjectKind::IsoWindow(IsoWindow {
                north,
                closed_sprite: Some(closed),
                open_sprite: Some(open),
                ..Default::default()
            }),
            Some(closed),
        );
        window.special = true;
        sq.objects.push(window);
        sq.recalc_properties(&st.world.sprites);
        scene
    }

    #[test]
    fn ordinary_shove_path_rejects_windows_and_missing_squares() {
        let scene = window_fixture(true);
        let at = |x, y, z| Mover { x, y, z };
        let p = at(2.5, 2.5, 0.0);
        assert!(scene.ordinary_shove_path(p, at(2.8, 2.5, 0.0)));
        assert!(scene.ordinary_shove_path(p, at(2.5, 3.2, 0.0)));
        assert!(!scene.ordinary_shove_path(p, at(2.5, 1.8, 0.0)));
        assert!(!scene.ordinary_shove_path(p, at(3.2, 1.8, 0.0)));
        assert!(!scene.ordinary_shove_path(at(3.5, 3.5, 0.0), at(4.1, 3.5, 0.0)));
        assert!(!scene.ordinary_shove_path(p, at(2.8, 2.5, 1.0)));
    }

    fn streaming_window_fixture(north: bool) -> Scene {
        let mut scene = window_fixture(north);
        let st = scene.state.as_mut().unwrap();
        let floor = st.world.sprites.get_sprite("test_floor");
        st.world.sprites.sprite_mut(floor).name = Some("test_floor".into());
        st.stream = Some(WorldStreamState {
            root: std::path::PathBuf::new(),
            save: None,
            rand: RandAbstract::new(java::Random::new(1)),
            locked_houses: 6,
            blood_lifespan: 0,
            window: ChunkWindow {
                cx: 0,
                cy: 0,
                radius: 1,
            },
            persist_worldgen: false,
            zones: Vec::new(),
            lotpack_cache: None,
            texture_catalog: None,
            parked: HashMap::new(),
            parking_order: VecDeque::new(),
            dirty: HashSet::new(),
            pending_save: HashSet::new(),
            own_chunks: HashSet::new(),
            erosion: None,
            waiting_changes: HashMap::new(),
            kept_files: HashSet::new(),
        });
        scene
    }

    #[test]
    fn a_new_cell_publishes_only_the_chunks_it_changed() {
        let mut worker = streaming_window_fixture(true);
        let mut cache = StreamSnapshotCache::default();
        let first = worker.stream_snapshot(&mut cache, StreamReport::default(), true);
        let chunks = first.unwrap().presentations.len();
        assert!(chunks > 0);
        worker.state.as_mut().unwrap().bounds.2 += 1;
        let next = worker.stream_snapshot(&mut cache, StreamReport::default(), false);
        let next = next.unwrap();
        assert!(next.rooms.is_some() && next.presentations.is_empty());
        // the worker still holds every presentation, and one that did change is published
        assert_eq!(worker.presentations.len(), chunks);
        let key = *worker.presentations.keys().next().unwrap();
        worker
            .presentations
            .insert(key, Arc::new(ChunkPresentation::default()));
        worker.state.as_mut().unwrap().bounds.2 += 1;
        let next = worker.stream_snapshot(&mut cache, StreamReport::default(), false);
        let sent = next.unwrap().presentations;
        assert_eq!(sent.iter().map(|(k, _)| *k).collect::<Vec<_>>(), [key]);
    }

    #[test]
    fn fbo_chunk_revisions_follow_stream_publication_and_neighbor_dependencies() {
        let mut worker = streaming_window_fixture(true);
        let mut main = streaming_window_fixture(true);
        let mut cache = StreamSnapshotCache::default();
        let flags = StaticRenderFlags::default();
        let mut info_cache = StaticRenderInfoCache::default();
        // A distant resident chunk must survive both a sprite change and
        // the removal/reinsertion of an unrelated chunk without a cache miss.
        for scene in [&mut worker, &mut main] {
            scene.atlas.width = 16;
            scene.atlas.height = 16;
            for (ax, name) in [(0, "test_floor"), (1, "window_closed"), (2, "window_open")] {
                scene.atlas.sprites.insert(
                    name.into(),
                    zomboid_content::atlas::Sprite {
                        layer: 0,
                        ax,
                        ay: 0,
                        w: 1,
                        h: 1,
                        off_x: 0,
                        off_y: 0,
                        orig_w: 1,
                        orig_h: 1,
                    },
                );
            }
            let st = scene.state.as_mut().unwrap();
            for (wx, wy) in [(1, 0), (2, 0)] {
                let mut chunk = IsoChunk::new(wx, wy);
                let mut square = IsoGridSquare::new(wx * 8, 0, 0);
                square.objects.push(IsoObject::new(
                    ObjectKind::IsoObject,
                    Some(st.world.sprites.get_sprite("test_floor")),
                ));
                square.recalc_properties(&st.world.sprites);
                chunk.set_square(0, 0, 0, Some(square));
                chunk.set_loaded();
                st.chunk_index.insert((wx, wy), st.chunks.len());
                st.chunks.push(chunk);
            }
        }
        let publish =
            |main: &mut Scene, worker: &mut Scene, cache: &mut StreamSnapshotCache, initial| {
                let snapshot = worker
                    .stream_snapshot(cache, StreamReport::default(), initial)
                    .unwrap();
                let atlas = snapshot.atlas.as_ref().unwrap_or(&main.atlas);
                let names: HashMap<_, _> = atlas
                    .sprites
                    .iter()
                    .map(|(n, s)| ((s.layer, s.ax, s.ay), n.clone()))
                    .collect();
                let mut seen = HashSet::new();
                let reference = main
                    .prospective_depth_instances(&snapshot)
                    .into_iter()
                    .filter_map(|(i, k)| {
                        let key = (
                            i.layer.round() as u32,
                            (i.uv[0] * atlas.width as f32).round() as u32,
                            (i.uv[1] * atlas.height as f32).round() as u32,
                        );
                        seen.insert(key).then(|| (names[&key].clone(), k))
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    main.prospective_sprite_depths(&snapshot).unwrap(),
                    reference
                );
                main.accept_stream_snapshot(snapshot).unwrap();
            };
        let revisions = |scene: &Scene| {
            [(0, 0), (1, 0), (-1, -1), (2, 0)].map(|(x, y)| scene.fbo_chunk_revision(x, y))
        };
        publish(&mut main, &mut worker, &mut cache, true);
        let first = main.fbo_chunks_cached(&flags, &mut info_cache).unwrap();
        let distant = first.iter().find(|c| c.key == (2, 0)).unwrap().clone();
        assert!(!distant.sprites.is_empty());
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );
        let before = revisions(&main);
        publish(&mut main, &mut worker, &mut cache, false);
        assert_eq!(revisions(&main), before);
        let next = main.fbo_chunks_cached(&flags, &mut info_cache).unwrap();
        assert_eq!(info_cache.last_changed_chunks(), (&[][..], &[][..]));
        assert!(first
            .iter()
            .zip(&next)
            .all(|(a, b)| std::sync::Arc::ptr_eq(a, b)));

        let target = worker
            .window_in_direction((2, 2, 0), D::N)
            .unwrap()
            .unwrap();
        worker.toggle_window_unrebuilt(target).unwrap();
        assert_eq!(revisions(&main), before);
        publish(&mut main, &mut worker, &mut cache, false);
        let after = revisions(&main);
        for i in 0..3 {
            assert_ne!(after[i], before[i]);
        }
        assert_eq!(after[3], before[3]);
        assert!(main.observe_window(target).unwrap().open);
        let next = main.fbo_chunks_cached(&flags, &mut info_cache).unwrap();
        assert_eq!(
            info_cache.last_changed_chunks(),
            (&[(0, 0), (1, 0)][..], &[][..])
        );
        assert!(std::sync::Arc::ptr_eq(
            &distant,
            next.iter().find(|c| c.key == (2, 0)).unwrap()
        ));
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );

        let st = worker.state.as_mut().unwrap();
        let removed = st.chunks.remove(0);
        st.chunk_index = st
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        publish(&mut main, &mut worker, &mut cache, false);
        let absent = revisions(&main);
        for i in 0..3 {
            assert_ne!(absent[i], after[i]);
        }
        assert_eq!(absent[3], after[3]);
        assert_eq!(absent[2], 0, "outside the current dependency halo");
        assert!(!main.fbo_chunk_revisions.contains_key(&(-1, -1)));
        assert!(main.observe_window(target).is_err());
        main.fbo_chunks_cached(&flags, &mut info_cache).unwrap();
        assert_eq!(info_cache.last_changed_chunks().1, &[(0, 0)]);
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );
        publish(&mut main, &mut worker, &mut cache, false);
        assert_eq!(revisions(&main), absent);

        let st = worker.state.as_mut().unwrap();
        st.chunk_index.insert((0, 0), st.chunks.len());
        st.chunks.push(removed);
        worker.stream_touched.insert((0, 0));
        publish(&mut main, &mut worker, &mut cache, false);
        let restored = revisions(&main);
        for i in 0..3 {
            assert_ne!(restored[i], absent[i]);
        }
        assert_eq!(restored[3], absent[3]);
        assert!(main.observe_window(target).unwrap().open);
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );

        // An unsuccessful filter leaves every revision alone. A successful
        // filter, its subsequent restoration and a full rebuild affect all.
        assert_eq!(main.retain_rooms(2.5, 2.5, 0, false, None), None);
        assert_eq!(revisions(&main), restored);
        main.rooms.insert((2, 2, 0), 1);
        assert_eq!(main.retain_rooms(2.5, 2.5, 0, false, None), Some(1));
        let filtered = revisions(&main);
        for i in 0..4 {
            assert_ne!(filtered[i], restored[i]);
        }
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );
        publish(&mut main, &mut worker, &mut cache, false);
        let unfiltered = revisions(&main);
        for i in 0..4 {
            assert_ne!(unfiltered[i], filtered[i]);
        }
        main.rebuild();
        let rebuilt = revisions(&main);
        for i in 0..4 {
            assert_ne!(rebuilt[i], unfiltered[i]);
        }
        assert_eq!(
            main.fbo_render_info_cached(&flags, &mut info_cache)
                .unwrap(),
            main.fbo_render_info(&flags).unwrap()
        );
    }

    #[test]
    fn window_identity_mutation_climb_and_reverse_query() {
        for (north, front, behind, other) in [
            (true, D::N, D::S, (2, 1, 0)),
            (false, D::W, D::E, (1, 2, 0)),
        ] {
            let mut scene = window_fixture(north);
            let owner = (2, 2, 0);
            let pos = Mover {
                x: 2.5,
                y: 2.5,
                z: 0.,
            };
            let target = scene.player_window_context(pos, front).unwrap().unwrap();
            assert_eq!(target.square, owner);
            assert_eq!(target.object_index, 1);
            assert_eq!(target.span, (owner, other));
            assert!(!target.open);
            assert!(scene.window_climb_span(target).is_err());
            assert_eq!(
                scene.player_window_context(pos, behind).unwrap(),
                Some(target)
            );
            let reverse = scene.window_in_direction(other, behind).unwrap().unwrap();
            assert_eq!(reverse.span, (other, owner));
            assert_eq!(reverse.square, owner);
            scene.toggle_window_unrebuilt(target).unwrap();
            let opened = scene.window_in_direction(owner, front).unwrap().unwrap();
            assert!(opened.open);
            assert_eq!(scene.observe_window(target).unwrap(), opened);
            assert_eq!(scene.window_climb_span(opened).unwrap(), (owner, other));
            assert!(scene.toggle_window_unrebuilt(target).is_err());
            let st = scene.state.as_ref().unwrap();
            let obj = &st.get_grid_square(2, 2, 0).unwrap().objects[1];
            let ObjectKind::IsoWindow(w) = &obj.kind else {
                panic!("missing window");
            };
            assert_eq!(obj.sprite, w.open_sprite);
            assert!(scene.stream_touched.contains(&(0, 0)));
            scene.toggle_window_unrebuilt(opened).unwrap();
            assert_eq!(
                scene.window_in_direction(owner, front).unwrap(),
                Some(target)
            );
            assert_eq!(scene.observe_window(opened).unwrap(), target);
            let st = scene.state.as_ref().unwrap();
            let obj = &st.get_grid_square(2, 2, 0).unwrap().objects[1];
            let ObjectKind::IsoWindow(w) = &obj.kind else {
                panic!("missing window");
            };
            assert_eq!(obj.sprite, w.closed_sprite);
        }
    }

    #[test]
    fn window_rejects_stale_and_locked() {
        let mut scene = window_fixture(true);
        let target = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        w.locked = true;
        assert!(scene.toggle_window_unrebuilt(target).is_err());
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        w.locked = false;
        w.perma_locked = true;
        let jammed = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert!(jammed.perma_locked);
        assert!(scene.toggle_window_unrebuilt(jammed).is_err());
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        w.perma_locked = false;
        st.square_mut(2, 2, 0)
            .unwrap()
            .objects
            .insert(0, IsoObject::new(ObjectKind::IsoObject, None));
        assert!(scene.toggle_window_unrebuilt(target).is_err());
        assert!(scene.observe_window(target).is_err());
    }

    #[test]
    fn locked_window_success_and_permanent_jam_are_distinct_events() {
        use zomboid_engine::zombie::characters::player_window::WindowMutation;
        let mut scene = window_fixture(true);
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        w.locked = true;
        sq.properties.set(F::exterior);
        let locked = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert!(locked.locked && locked.exterior && !locked.perma_locked && !locked.open);
        assert_eq!(
            scene.find_locked_window_fixture(false, true).unwrap().2,
            locked
        );
        assert!(scene
            .mutate_window_unrebuilt(locked, WindowMutation::Toggle { open: false })
            .is_err());
        scene
            .mutate_window_unrebuilt(locked, WindowMutation::BreakLock)
            .unwrap();
        let jammed = scene.observe_window(locked).unwrap();
        assert!(jammed.perma_locked && jammed.locked && !jammed.open);
        assert!(scene
            .mutate_window_unrebuilt(locked, WindowMutation::Toggle { open: true })
            .is_err());
        assert!(scene
            .mutate_window_unrebuilt(jammed, WindowMutation::Toggle { open: true })
            .is_err());
        assert!(scene
            .mutate_window_unrebuilt(jammed, WindowMutation::BreakLock)
            .is_err());
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        // Separate fixture state: a normally locked window approached from inside.
        w.perma_locked = false;
        sq.room_id = 1;
        sq.properties.unset(F::exterior);
        let interior = scene.observe_window(locked).unwrap();
        assert!(interior.locked && !interior.exterior && !interior.perma_locked);
        assert!(scene.break_window_lock_unrebuilt(interior).is_err());
        scene
            .mutate_window_unrebuilt(interior, WindowMutation::Toggle { open: true })
            .unwrap();
        let opened = scene.observe_window(interior).unwrap();
        assert!(opened.open && !opened.locked && !opened.perma_locked);
        assert!(scene
            .mutate_window_unrebuilt(interior, WindowMutation::Toggle { open: true })
            .is_err());
    }

    #[test]
    fn locked_window_jam_is_published_in_worker_snapshot() {
        use zomboid_engine::zombie::characters::player_window::WindowMutation;
        let mut worker = streaming_window_fixture(true);
        let mut main = streaming_window_fixture(true);
        let sq = worker.state.as_mut().unwrap().square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("missing window");
        };
        w.locked = true;
        sq.properties.set(F::exterior);
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), true)
                .unwrap(),
        )
        .unwrap();
        let locked = main.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert!(locked.locked && locked.exterior && !locked.perma_locked);
        worker
            .mutate_window_unrebuilt(locked, WindowMutation::BreakLock)
            .unwrap();
        assert_eq!(main.observe_window(locked).unwrap(), locked);
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        let jammed = main.observe_window(locked).unwrap();
        assert_eq!(
            jammed,
            WindowTarget {
                perma_locked: true,
                ..locked
            }
        );
        assert!(main
            .state
            .as_ref()
            .unwrap()
            .stream
            .as_ref()
            .unwrap()
            .dirty
            .contains(&(0, 0)));
    }

    #[test]
    fn smashed_window_glass_removal_is_exact_and_allows_clean_traversal() {
        let mut scene = window_fixture(true);
        let st = scene.state.as_mut().unwrap();
        let smashed = st.world.sprites.add_sprite_with_id("window_smashed", 1003);
        let removed = st.world.sprites.add_sprite_with_id("window_removed", 1004);
        for (sprite, name) in [(smashed, "window_smashed"), (removed, "window_removed")] {
            let s = st.world.sprites.sprite_mut(sprite);
            s.name = Some(name.into());
            s.properties.set(F::windowN);
            s.properties.set(F::collideN);
        }
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let obj = &mut sq.objects[1];
        let ObjectKind::IsoWindow(w) = &mut obj.kind else {
            panic!("missing window");
        };
        w.smashed = true;
        w.health = 0;
        w.smashed_sprite = Some(smashed);
        w.glass_removed_sprite = Some(removed);
        obj.sprite = Some(smashed);
        sq.recalc_properties(&st.world.sprites);
        let target = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert!(target.smashed && !target.glass_removed && !target.open);
        // The controller owns the glass scratch decision, not collision.
        assert_eq!(scene.window_climb_span(target).unwrap(), target.span);
        assert!(scene.toggle_window_unrebuilt(target).is_err());
        scene.remove_window_glass_unrebuilt(target).unwrap();
        let cleared = scene.observe_window(target).unwrap();
        assert!(cleared.smashed && cleared.glass_removed && !cleared.open);
        assert_eq!(scene.window_climb_span(cleared).unwrap(), target.span);
        assert_eq!(
            scene
                .state
                .as_ref()
                .unwrap()
                .get_grid_square(2, 2, 0)
                .unwrap()
                .objects[1]
                .sprite,
            Some(removed)
        );
        assert!(scene.remove_window_glass_unrebuilt(target).is_err());
        assert!(scene.remove_window_glass_unrebuilt(cleared).is_err());
    }

    fn auxiliary_window_fixture(north: bool) -> Scene {
        let mut scene = streaming_window_fixture(north);
        let st = scene.state.as_mut().unwrap();
        let smashed = st.world.sprites.add_sprite_with_id("window_smashed", 1003);
        let removed = st.world.sprites.add_sprite_with_id("window_removed", 1004);
        for (sprite, name) in [(smashed, "window_smashed"), (removed, "window_removed")] {
            let s = st.world.sprites.sprite_mut(sprite);
            s.name = Some(name.into());
            s.properties
                .set(if north { F::windowN } else { F::windowW });
            s.properties
                .set(if north { F::collideN } else { F::collideW });
        }
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoWindow(w) = &mut sq.objects[1].kind else {
            panic!("window fixture missing");
        };
        w.smashed_sprite = Some(smashed);
        w.glass_removed_sprite = Some(removed);
        for (index, name) in window_runtime_sprite_names().enumerate() {
            let r = st
                .world
                .sprites
                .add_sprite_with_id(&name, 3000 + index as i32);
            let s = st.world.sprites.sprite_mut(r);
            s.name = Some(name.clone());
            if let Some(i) = name.strip_prefix("fixtures_windows_curtains_01_") {
                s.tile_type =
                    curtain_type([D::W, D::E, D::N, D::S][(i.parse::<usize>().unwrap() - 16) % 4]);
            }
        }
        scene
    }

    fn floor_glass_fixture() -> Scene {
        let mut scene = auxiliary_window_fixture(true);
        let st = scene.state.as_mut().unwrap();
        let props = BTreeMap::from([
            ("IsMoveAble".to_owned(), vec![String::new()]),
            ("CustomItem".to_owned(), vec!["Base.BrokenGlass".to_owned()]),
            ("IsoType".to_owned(), vec!["IsoBrokenGlass".to_owned()]),
            ("MoveType".to_owned(), vec!["FloorRug".to_owned()]),
        ]);
        st.world.alias.generate(&props, &[]);
        for i in 0..4 {
            let r = st.world.sprites.named_map[&format!("brokenglass_1_{i}")];
            let p = &mut st.world.sprites.sprite_mut(r).properties;
            for (key, values) in &props {
                p.set_str(&st.world.alias, key, &values[0], false);
            }
        }
        scene
    }

    #[test]
    fn floor_glass_pickup_validates_identity_and_worker_ack() {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        let mut worker = floor_glass_fixture();
        let mut main = floor_glass_fixture();
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), true)
                .unwrap(),
        )
        .unwrap();
        let window = worker
            .window_in_direction((2, 2, 0), D::N)
            .unwrap()
            .unwrap();
        let coords = window.span.1;
        worker
            .mutate_window_unrebuilt(
                window,
                M::Smash {
                    floor_glass: Some(2),
                },
            )
            .unwrap();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        let target = main.floor_glass_target(coords).unwrap().unwrap();
        assert_eq!(target.variant, 2);
        assert!(main.has_floor_glass(coords));
        assert!(!main.floor_glass_pickup_observed(target).unwrap());
        assert!(worker
            .pickup_floor_glass_unrebuilt(FloorGlassTarget {
                variant: 1,
                ..target
            })
            .is_err());
        worker.pickup_floor_glass_unrebuilt(target).unwrap();
        assert!(worker.pickup_floor_glass_unrebuilt(target).is_err());
        assert!(!main.floor_glass_pickup_observed(target).unwrap());
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        assert!(main.floor_glass_pickup_observed(target).unwrap());
        assert!(!main.has_floor_glass(coords));
        let after = main.observe_window(window).unwrap();
        assert!(after.smashed && !after.glass_removed && after.floor_glass.is_none());
        assert!(main
            .state
            .as_ref()
            .unwrap()
            .stream
            .as_ref()
            .unwrap()
            .dirty
            .contains(&(0, 0)));
    }

    #[test]
    fn floor_glass_hazard_is_special_only_and_pickup_rejects_index_shifts() {
        let mut scene = floor_glass_fixture();
        let coords = (2, 1, 0);
        let st = scene.state.as_mut().unwrap();
        let sprite = st.world.sprites.named_map["brokenglass_1_0"];
        let sq = st.square_mut(coords.0, coords.1, coords.2).unwrap();
        sq.objects
            .push(IsoObject::new(ObjectKind::IsoBrokenGlass, Some(sprite)));
        assert!(!scene.has_floor_glass(coords));
        assert!(scene.floor_glass_target(coords).unwrap().is_none());
        let st = scene.state.as_mut().unwrap();
        st.square_mut(coords.0, coords.1, coords.2)
            .unwrap()
            .objects
            .last_mut()
            .unwrap()
            .special = true;
        let target = scene.floor_glass_target(coords).unwrap().unwrap();
        assert!(scene.has_floor_glass(coords));
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(coords.0, coords.1, coords.2).unwrap();
        sq.objects.push(IsoObject::new(ObjectKind::IsoObject, None));
        assert!(scene.pickup_floor_glass_unrebuilt(target).is_err());
        assert!(scene.has_floor_glass(coords));
        assert!(scene.floor_glass_pickup_observed(target).is_err());
    }

    #[test]
    fn floor_glass_pickup_context_requires_same_square_or_cardinal_clear_reach() {
        let mut scene = floor_glass_fixture();
        let coords = (2, 1, 0);
        let st = scene.state.as_mut().unwrap();
        let sprite = st.world.sprites.named_map["brokenglass_1_0"];
        let mut obj = IsoObject::new(ObjectKind::IsoBrokenGlass, Some(sprite));
        obj.special = true;
        st.square_mut(coords.0, coords.1, coords.2)
            .unwrap()
            .objects
            .push(obj);
        let target = scene.floor_glass_target(coords).unwrap().unwrap();
        // West is a plain floor edge; south has an actual window.
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 1.5,
                    y: 1.5,
                    z: 0.0
                },
                target
            )
            .is_ok());
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 2.5,
                    y: 1.5,
                    z: 0.0
                },
                target
            )
            .is_ok());
        for pos in [
            Mover {
                x: 2.5,
                y: 2.5,
                z: 0.0,
            },
            Mover {
                x: 1.5,
                y: 2.5,
                z: 0.0,
            },
            Mover {
                x: 2.5,
                y: 1.5,
                z: 1.0,
            },
            Mover {
                x: 1.5,
                y: 1.5,
                z: 1.0,
            },
            Mover {
                x: 0.5,
                y: 1.5,
                z: 0.0,
            },
            Mover {
                x: f32::NAN,
                y: 1.5,
                z: 0.0,
            },
        ] {
            assert!(
                scene.floor_glass_pickup_context(pos, target).is_err(),
                "{pos:?}"
            );
        }
        let st = scene.state.as_mut().unwrap();
        let sq = st.square_mut(2, 1, 0).unwrap();
        sq.properties.set(F::collideW);
        sq.properties.set(F::collideN);
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 1.5,
                    y: 1.5,
                    z: 0.0
                },
                target
            )
            .is_err());
        // The same square does not redirect or cross either boundary.
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 2.0,
                    y: 1.0,
                    z: 0.0
                },
                target
            )
            .is_ok());
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 2.99,
                    y: 1.99,
                    z: 0.0
                },
                target
            )
            .is_ok());
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 2.5,
                    y: 0.99,
                    z: 0.0
                },
                target
            )
            .is_err());
        scene.pickup_floor_glass_unrebuilt(target).unwrap();
        assert!(scene
            .floor_glass_pickup_context(
                Mover {
                    x: 2.5,
                    y: 1.5,
                    z: 0.0
                },
                target
            )
            .is_err());
    }

    #[test]
    fn smash_sheet_and_wooden_barricades_acknowledge_exact_worker_mutations() {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        let mut worker = auxiliary_window_fixture(true);
        let mut main = auxiliary_window_fixture(true);
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), true)
                .unwrap(),
        )
        .unwrap();
        let target = main.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert!(main.window_smash_spawns_glass(target).unwrap());
        assert!(worker
            .mutate_window_unrebuilt(target, M::Smash { floor_glass: None })
            .is_err());
        let mut target = target;
        for mutation in [
            M::Smash {
                floor_glass: Some(2),
            },
            M::RemoveGlass,
            M::AddSheet,
            M::ToggleCurtain,
            M::Barricade { plank_health: 750 },
            M::Barricade { plank_health: 950 },
            M::Barricade { plank_health: 1000 },
            M::Unbarricade,
            M::Unbarricade,
            M::Unbarricade,
            M::RemoveSheet,
        ] {
            assert!(
                main.validate_window_mutation(target, mutation).is_ok(),
                "{mutation:?}"
            );
            worker.mutate_window_unrebuilt(target, mutation).unwrap();
            assert_eq!(main.observe_window(target).unwrap(), target);
            main.accept_stream_snapshot(
                worker
                    .stream_snapshot(&mut cache, StreamReport::default(), false)
                    .unwrap(),
            )
            .unwrap();
            let after = main.observe_window(target).unwrap();
            assert!(
                target.mutation_observed(mutation, after),
                "{mutation:?}: {target:?} -> {after:?}"
            );
            assert!(
                worker.mutate_window_unrebuilt(target, mutation).is_err(),
                "duplicate {mutation:?}"
            );
            assert_eq!(after.square, target.square);
            assert_eq!(after.object_index, target.object_index);
            if after.barricade.is_some() {
                assert!(main.window_climb_span(after).is_err());
            }
            target = after;
        }
        assert_eq!(target.health, 0);
        assert!(target.smashed && target.glass_removed && !target.open);
        assert_eq!(target.floor_glass, Some(2));
        assert!(target.barricade.is_none() && target.curtain.is_none());
        assert_eq!(main.window_climb_span(target).unwrap(), target.span);
        assert!(main
            .state
            .as_ref()
            .unwrap()
            .stream
            .as_ref()
            .unwrap()
            .dirty
            .contains(&(0, 0)));
    }

    #[test]
    fn opposite_side_barricade_blocks_traversal_but_not_character_side_removal() {
        use zomboid_engine::zombie::characters::player_window::WindowMutation as M;
        let mut scene = auxiliary_window_fixture(false);
        let target = scene.window_in_direction((1, 2, 0), D::E).unwrap().unwrap();
        scene.mutate_window_unrebuilt(target, M::AddSheet).unwrap();
        let target = scene.observe_window(target).unwrap();
        scene
            .mutate_window_unrebuilt(target, M::Barricade { plank_health: 650 })
            .unwrap();
        let after = scene.observe_window(target).unwrap();
        assert!(target.mutation_observed(M::Barricade { plank_health: 650 }, after));
        assert_eq!(after.barricade.unwrap().last_plank_health(), Some(650));
        let reverse = scene.window_in_direction((2, 2, 0), D::W).unwrap().unwrap();
        assert!(reverse.barricade.is_none());
        assert_eq!(reverse.opposite_barricade, after.barricade);
        assert!(scene
            .mutate_window_unrebuilt(reverse, M::Unbarricade)
            .is_err());
        scene
            .mutate_window_unrebuilt(after, M::Unbarricade)
            .unwrap();
        let removed = scene.observe_window(after).unwrap();
        assert!(after.mutation_observed(M::Unbarricade, removed));
        assert!(removed.curtain.is_some() && removed.barricade.is_none());
    }

    /// IsoWindow.canClimbThroughHelper: what stands behind a window can stop the climb, never the blow or the opening;
    /// without a floor there the climb is a fall.
    #[test]
    fn what_stands_behind_a_window_stops_only_the_climb() {
        for (flag, climb) in [
            (None, Ok(true)),
            (Some(F::bed), Ok(true)),
            (Some(F::solid), Err(())),
            (Some(F::water), Err(())),
        ] {
            let mut scene = auxiliary_window_fixture(true);
            let st = scene.state.as_mut().unwrap();
            let behind = st.square_mut(2, 1, 0).unwrap();
            if let Some(f) = flag {
                behind.properties.set(f);
            }
            let t = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
            assert!(scene.window_smash_spawns_glass(t).is_ok(), "{flag:?}");
            scene.toggle_window_unrebuilt(t).unwrap();
            let t = scene.observe_window(t).unwrap();
            assert_eq!(
                scene.window_climb_floor(t).map_err(|_| ()),
                climb,
                "{flag:?}"
            );
        }
        let mut scene = auxiliary_window_fixture(true);
        let t = scene.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        scene.toggle_window_unrebuilt(t).unwrap();
        let st = scene.state.as_mut().unwrap();
        let behind = st.square_mut(2, 1, 0).unwrap();
        behind.properties.unset(F::solidfloor);
        let t = scene.observe_window(t).unwrap();
        assert_eq!(scene.window_climb_floor(t), Ok(false));
    }

    /// IsoWindow.load gives the shared sprites their window flags: without them no window of a save was usable.
    #[test]
    fn a_saved_window_from_the_worker_is_a_window() {
        use zomboid_engine::zombie::iso::chunk_save::{ClassSave, ObjectSave};
        let mut worker = streaming_window_fixture(true);
        let mut main = streaming_window_fixture(true);
        let st = worker.state.as_mut().unwrap();
        let window = &mut st.square_mut(2, 2, 0).unwrap().objects[1];
        let ObjectKind::IsoWindow(w) = &window.kind else {
            panic!("no window");
        };
        window.save = Some(Box::new(ObjectSave {
            class: ClassSave::Window {
                health: w.health,
                max_health: w.max_health,
            },
            ..Default::default()
        }));
        let sm = &mut main.state.as_mut().unwrap().world.sprites;
        for name in ["window_closed", "window_open"] {
            let sprite = sm.get_sprite(name);
            sm.sprite_mut(sprite).properties.unset(F::windowN);
        }
        let mut cache = StreamSnapshotCache::default();
        let snapshot = worker.stream_snapshot(&mut cache, StreamReport::default(), true);
        main.accept_stream_snapshot(snapshot.unwrap()).unwrap();
        assert!(main.window_in_direction((2, 2, 0), D::N).unwrap().is_some());
        assert!(main.window_worked_from((2, 1, 0), (2, 2, 0), 1).is_ok());
    }

    #[test]
    fn edited_window_chunk_survives_parking_and_clean_cache_pressure() {
        let mut worker = streaming_window_fixture(true);
        let mut main = streaming_window_fixture(true);
        // Raw installed open window sprites lack windowN/W until the
        // constructor copies the closed sprite properties.
        let sm = &mut main.state.as_mut().unwrap().world.sprites;
        let open = sm.get_sprite("window_open");
        sm.sprite_mut(open).properties.unset(F::windowN);
        let mut cache = StreamSnapshotCache::default();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), true)
                .unwrap(),
        )
        .unwrap();
        let target = main.window_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        worker.toggle_window_unrebuilt(target).unwrap();
        assert!(!main.observe_window(target).unwrap().open);
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        assert!(main.observe_window(target).unwrap().open);
        assert!(main
            .state
            .as_ref()
            .unwrap()
            .stream
            .as_ref()
            .unwrap()
            .dirty
            .contains(&(0, 0)));
        let st = worker.state.as_mut().unwrap();
        let stream = st.stream.as_mut().unwrap();
        assert!(stream.dirty.contains(&(0, 0)));
        stream.park(st.chunks.pop().unwrap());
        st.chunk_index.clear();
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        assert!(main.observe_window(target).is_err());
        for scene in [&mut worker, &mut main] {
            let stream = scene.state.as_mut().unwrap().stream.as_mut().unwrap();
            for x in 1..300 {
                stream.park(IsoChunk::new(x, 0));
            }
            assert!(stream.parked.contains_key(&(0, 0)));
        }
        // Same cached-chunk path used by stream_around_budget, prior to
        // optional WorldGen registration and neighbour postprocessing.
        for scene in [&mut worker, &mut main] {
            let st = scene.state.as_mut().unwrap();
            let stream = st.stream.as_mut().unwrap();
            let mut restored = stream.parked.remove(&(0, 0)).unwrap();
            stream.parking_order.retain(|key| *key != (0, 0));
            restored.set_loaded();
            st.chunks.push(restored);
            st.chunk_index.insert((0, 0), 0);
            scene.stream_touched.insert((0, 0));
            assert!(scene.observe_window(target).unwrap().open);
        }
        main.accept_stream_snapshot(
            worker
                .stream_snapshot(&mut cache, StreamReport::default(), false)
                .unwrap(),
        )
        .unwrap();
        assert!(main.observe_window(target).unwrap().open);
    }

    #[test]
    fn door_keys_match_exact_identity_and_built_door_rules() {
        use zomboid_engine::zombie::iso::iso_object::IsoThumpable;
        let mut scene = window_fixture(true);
        let st = scene.state.as_mut().unwrap();
        let closed = st
            .world
            .sprites
            .add_sprite_with_id("keyed_door_closed", 2001);
        let open = st.world.sprites.add_sprite_with_id("keyed_door_open", 2002);
        st.world.sprites.sprite_mut(closed).name = Some("keyed_door_closed".into());
        st.world.sprites.sprite_mut(open).name = Some("keyed_door_open".into());
        st.world.sprites.sprite_mut(closed).properties.set(F::doorN);
        st.world.sprites.sprite_mut(open).properties.set(F::doorW);
        for built in [false, true] {
            let st = scene.state.as_mut().unwrap();
            let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
            let kind = if built {
                ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                    is_door: true,
                    north: true,
                    locked: true,
                    locked_by_key: true,
                    key_id: 7341,
                    closed_sprite: Some(closed),
                    open_sprite: Some(open),
                    ..Default::default()
                }))
            } else {
                ObjectKind::IsoDoor(IsoDoor {
                    north: true,
                    locked: true,
                    locked_by_key: true,
                    key_id: 7341,
                    closed_sprite: Some(closed),
                    open_sprite: Some(open),
                    ..Default::default()
                })
            };
            let mut door = IsoObject::new(kind, Some(closed));
            door.special = true;
            sq.objects[1] = door;
            sq.recalc_properties(&st.world.sprites);
            let wrong = scene
                .door_in_direction_with_keys((2, 1, 0), D::S, &[7342])
                .unwrap()
                .unwrap();
            assert_eq!(wrong.outcome, DoorOutcome::Locked);
            assert!(!scene.toggle_door_target_unrebuilt(wrong).unwrap());
            let right = scene
                .door_in_direction_with_keys((2, 1, 0), D::S, &[7341])
                .unwrap()
                .unwrap();
            assert_eq!(right.outcome, DoorOutcome::Toggle);
            assert!(scene.toggle_door_target_unrebuilt(right).unwrap());
            let obj = &scene
                .state
                .as_ref()
                .unwrap()
                .get_grid_square(2, 2, 0)
                .unwrap()
                .objects[1];
            assert_eq!(obj.sprite, Some(open));
        }
    }

    #[test]
    fn directional_door_uses_owner_and_open_sprite_edge_without_nearest_search() {
        let mut scene = window_fixture(true);
        let st = scene.state.as_mut().unwrap();
        let closed = st.world.sprites.add_sprite_with_id("door_closed", 2001);
        let open = st.world.sprites.add_sprite_with_id("door_open", 2002);
        for (sprite, name, flag) in [
            (closed, "door_closed", F::doorN),
            (open, "door_open", F::doorW),
        ] {
            let s = st.world.sprites.sprite_mut(sprite);
            s.name = Some(name.into());
            s.properties.set(flag);
        }
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let mut door = IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                north: true,
                closed_sprite: Some(closed),
                open_sprite: Some(open),
                ..Default::default()
            }),
            Some(closed),
        );
        door.special = true;
        sq.objects[1] = door;
        sq.recalc_properties(&st.world.sprites);
        let pos = Mover {
            x: 2.5,
            y: 2.5,
            z: 0.,
        };
        assert_eq!(scene.player_window_context(pos, D::N).unwrap(), None);
        assert_eq!(scene.player_door_context(pos, D::E).unwrap(), None);
        let target = scene.player_door_context(pos, D::N).unwrap().unwrap();
        assert_eq!(target.square, (2, 2, 0));
        assert_eq!(target.object_index, 1);
        assert_eq!(
            scene
                .door_in_direction((2, 1, 0), D::S)
                .unwrap()
                .unwrap()
                .square,
            target.square
        );
        assert!(!target.open);
        scene.toggle_door_target_unrebuilt(target).unwrap();
        assert!(scene.toggle_door_target_unrebuilt(target).is_err());
        let opened = scene.player_door_context(pos, D::W).unwrap().unwrap();
        assert!(opened.open);
        assert_eq!(opened.square, target.square);
        assert_eq!(opened.direction, D::W);
        scene.toggle_door_target_unrebuilt(opened).unwrap();
        assert_eq!(scene.player_door_context(pos, D::N).unwrap(), Some(target));

        // Both outside: a locked door is a normal denied interaction, not
        // an unsupported object, and its sprite/state must remain unchanged.
        let st = scene.state.as_mut().unwrap();
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoDoor(d) = &mut sq.objects[1].kind else {
            unreachable!()
        };
        d.locked = true;
        d.locked_by_key = true;
        let locked = scene.door_in_direction((2, 1, 0), D::S).unwrap().unwrap();
        assert_eq!(locked.outcome, DoorOutcome::Locked);
        assert!(!scene.toggle_door_target_unrebuilt(locked).unwrap());
        assert_eq!(
            scene.door_in_direction((2, 1, 0), D::S).unwrap(),
            Some(locked)
        );

        // An actual room on the owner side grants the original inside unlock.
        let sq = scene.state.as_mut().unwrap().square_mut(2, 2, 0).unwrap();
        sq.room = Some(0);
        sq.room_id = 1;
        sq.properties.unset(F::exterior);
        let inside = scene.door_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert_eq!(inside.outcome, DoorOutcome::Toggle);
        scene.toggle_door_target_unrebuilt(inside).unwrap();
        let sq = scene
            .state
            .as_ref()
            .unwrap()
            .get_grid_square(2, 2, 0)
            .unwrap();
        let ObjectKind::IsoDoor(d) = &sq.objects[1].kind else {
            unreachable!()
        };
        assert!(d.open && !d.locked && !d.locked_by_key);

        // A script's change arrives as the door's whole state; an object that is another one by now is refused.
        use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
        let door = d.clone();
        // an item put on the ground and taken off it leaves the square as it was
        let count = sq.objects.len();
        let floor = |scene: &Scene| {
            let sq = scene.state.as_ref().unwrap().get_grid_square(2, 2, 0);
            let sq = sq.unwrap();
            (
                sq.objects.len(),
                sq.save.as_ref().unwrap().world_objects.clone(),
            )
        };
        let mut ground = zomboid_engine::zombie::inventory::inventory_item::InventoryItem::new(
            1,
            -1,
            zomboid_engine::zombie::inventory::inventory_item::ItemTemplate {
                full_type: "Base.Axe".into(),
                item_type: zomboid_engine::zombie::inventory::inventory_item::ItemType::Weapon,
                condition_max: 10,
                base_hunger: 0.,
            },
        );
        ground.id = 77;
        let save = Box::new(zomboid_engine::zombie::iso::chunk_save::ObjectSave {
            class: zomboid_engine::zombie::iso::chunk_save::ClassSave::WorldInventory(Box::new(
                zomboid_engine::zombie::iso::chunk_save::WorldInventorySave {
                    xoff: 0.5,
                    yoff: 0.5,
                    zoff: 0.,
                    offset_x: 0.,
                    offset_y: 0.,
                    item: Some(ground),
                    raw_item: vec![0; 5],
                    drop_time: 1.,
                    ignore_remove_sandbox: false,
                    extended_placement: false,
                },
            )),
            ..Default::default()
        });
        let at = (2, 2, 0);
        let add = WorldRequest::AddFloorItem { at, save };
        scene.set_object_unrebuilt(&add).unwrap();
        assert_eq!(floor(&scene), (count + 1, vec![count]));
        let take = WorldRequest::RemoveFloorItem { at, id: 77 };
        scene.set_object_unrebuilt(&take).unwrap();
        assert_eq!(floor(&scene), (count, vec![]));
        assert!(scene.set_object_unrebuilt(&take).is_err());
        let d = &door;
        let as_was = d.clone();
        let mut shut = as_was.clone();
        shut.open = false;
        shut.locked = true;
        shut.key_id = 7;
        for (door, index, sprite) in [(shut, 1, closed), (as_was, 1, open)] {
            let r = WorldRequest::Door {
                at: (2, 2, 0),
                index,
                door: door.clone(),
            };
            scene.set_object_unrebuilt(&r).unwrap();
            let sq = scene.state.as_ref().unwrap();
            let o = &sq.get_grid_square(2, 2, 0).unwrap().objects[1];
            assert_eq!(o.sprite, Some(sprite));
            // a walk opens the locked door from inside or with its key
            let (inside, outside) = ((2, 2, 0), (2, 1, 0));
            let opens = |a, b, keys: &[i32]| scene.closed_door_between(a, b, keys).is_some();
            assert_eq!(opens(inside, outside, &[]), !door.open);
            assert_eq!(opens(outside, inside, &[7]), !door.open);
            assert!(!opens(outside, inside, &[]));
            assert!(matches!(&o.kind, ObjectKind::IsoDoor(d) if *d == door));
        }
        let wrong = WorldRequest::Curtain {
            at: (2, 2, 0),
            index: 1,
            open: true,
        };
        assert!(scene.set_object_unrebuilt(&wrong).is_err());

        // A forced lock remains locked even from the matching interior room.
        let opened = scene.door_in_direction((2, 2, 0), D::W).unwrap().unwrap();
        scene.toggle_door_target_unrebuilt(opened).unwrap();
        let st = scene.state.as_mut().unwrap();
        st.world.alias.generate(
            &BTreeMap::from([("forceLocked".to_owned(), vec![String::new()])]),
            &[],
        );
        st.world.sprites.sprite_mut(closed).properties.set_str(
            &st.world.alias,
            "forceLocked",
            "",
            false,
        );
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let ObjectKind::IsoDoor(d) = &mut sq.objects[1].kind else {
            unreachable!()
        };
        d.locked = true;
        d.locked_by_key = true;
        let forced = scene.door_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert_eq!(forced.outcome, DoorOutcome::Locked);
        assert!(!scene.toggle_door_target_unrebuilt(forced).unwrap());

        // The original refuses a barricade before attempting an inside unlock.
        let st = scene.state.as_mut().unwrap();
        st.world
            .sprites
            .sprite_mut(closed)
            .properties
            .unset_str(&st.world.alias, "forceLocked");
        let sq = st.chunks[0].get_grid_square_mut(2, 2, 0).unwrap();
        let mut barricade = IsoObject::new(
            ObjectKind::IsoBarricade(zomboid_engine::zombie::iso::iso_object::IsoBarricade {
                direction: D::N,
                plank_health: [1000, 0, 0, 0],
                metal_health: 0,
                metal_bar_health: 0,
            }),
            None,
        );
        barricade.special = true;
        sq.objects.push(barricade);
        let barred = scene.door_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert_eq!(barred.outcome, DoorOutcome::Barricaded);
        assert!(!scene.toggle_door_target_unrebuilt(barred).unwrap());
        let sq = scene.state.as_mut().unwrap().square_mut(2, 2, 0).unwrap();
        sq.objects.pop();
        sq.properties.set(F::solidtrans);
        let obstructed = scene.door_in_direction((2, 2, 0), D::N).unwrap().unwrap();
        assert_eq!(obstructed.outcome, DoorOutcome::Obstructed);
        assert!(scene.toggle_door_target_unrebuilt(obstructed).unwrap());
        let sq = scene
            .state
            .as_ref()
            .unwrap()
            .get_grid_square(2, 2, 0)
            .unwrap();
        let ObjectKind::IsoDoor(d) = &sq.objects[1].kind else {
            unreachable!()
        };
        assert!(!d.open && !d.locked && !d.locked_by_key);
    }

    #[test]
    fn low_fence_context_uses_original_order_and_edge_owner() {
        let scene = fixture();
        let north = ((2, 2, 0), (2, 1, 0));
        let west = ((2, 2, 0), (1, 2, 0));
        assert_eq!(
            scene.low_fence_in_direction(north.0, D::N).unwrap(),
            Some(north)
        );
        assert_eq!(
            scene.low_fence_in_direction(north.1, D::S).unwrap(),
            Some((north.1, north.0))
        );
        assert_eq!(
            scene.low_fence_in_direction(west.1, D::E).unwrap(),
            Some((west.1, west.0))
        );
        assert_eq!(
            scene
                .player_low_fence_context(
                    Mover {
                        x: 2.75,
                        y: 2.25,
                        z: 0.
                    },
                    D::NW
                )
                .unwrap(),
            Some(north)
        );
        assert_eq!(
            scene
                .player_low_fence_context(
                    Mover {
                        x: 2.25,
                        y: 2.75,
                        z: 0.
                    },
                    D::NW
                )
                .unwrap(),
            Some(west)
        );
        assert_eq!(
            scene
                .player_low_fence_context(
                    Mover {
                        x: 2.5,
                        y: 2.5,
                        z: 0.
                    },
                    D::NW
                )
                .unwrap(),
            Some(west)
        );
        assert_eq!(
            scene
                .player_low_fence_context(
                    Mover {
                        x: 2.5,
                        y: 2.5,
                        z: 0.
                    },
                    D::S
                )
                .unwrap(),
            None
        );
    }

    #[test]
    fn low_fence_rejects_conflicting_geometry_and_missing_floor() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        st.square_mut(2, 1, 0).unwrap().properties.set(F::water);
        assert!(scene.low_fence_in_direction((2, 2, 0), D::N).is_err());
        let st = scene.state.as_mut().unwrap();
        st.square_mut(2, 1, 0).unwrap().properties.unset(F::water);
        st.square_mut(2, 3, 0).unwrap().objects.push(IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor::default()),
            None,
        ));
        assert!(scene
            .player_low_fence_context(
                Mover {
                    x: 2.5,
                    y: 2.5,
                    z: 0.
                },
                D::N
            )
            .is_err());
        let st = scene.state.as_mut().unwrap();
        st.chunks[0].set_square(2, 1, 0, None);
        assert_eq!(scene.low_fence_in_direction((2, 2, 0), D::N).unwrap(), None);
    }

    #[test]
    fn low_fence_rejects_tall_duplicate_and_flag_only_edges() {
        let mut scene = fixture();
        let st = scene.state.as_mut().unwrap();
        let center = st.square_mut(2, 2, 0).unwrap();
        center.properties.set(F::TallHoppableN);
        assert!(scene.low_fence_in_direction((2, 2, 0), D::N).is_err());
        let center = scene.state.as_mut().unwrap().square_mut(2, 2, 0).unwrap();
        center.properties.unset(F::TallHoppableN);
        center.objects.push(center.objects[1].clone());
        assert!(scene.low_fence_in_direction((2, 2, 0), D::N).is_err());
        let center = scene.state.as_mut().unwrap().square_mut(2, 2, 0).unwrap();
        center.objects.pop();
        center.objects.remove(1);
        assert!(scene.low_fence_in_direction((2, 2, 0), D::N).is_err());
        let mut scene = fixture();
        scene
            .state
            .as_mut()
            .unwrap()
            .square_mut(2, 1, 0)
            .unwrap()
            .objects
            .clear();
        assert!(scene.low_fence_in_direction((2, 2, 0), D::N).is_err());
    }

    #[test]
    fn traversal_bypasses_only_the_admitted_two_square_span() {
        let scene = fixture();
        let span = scene
            .low_fence_in_direction((2, 2, 0), D::N)
            .unwrap()
            .unwrap();
        assert!(traversal_ignores_collision(span, span.0, span.1));
        assert!(traversal_ignores_collision(span, span.1, span.0));
        assert!(!traversal_ignores_collision(span, span.0, (1, 2, 0)));
        assert!(!traversal_ignores_collision(span, span.1, (2, 0, 0)));
        assert!(!traversal_ignores_collision(span, span.1, (2, 2, 1)));
        assert!(!traversal_ignores_collision(
            ((2, 2, 0), (1, 1, 0)),
            (2, 2, 0),
            (1, 2, 0)
        ));
        assert!(!traversal_ignores_collision(
            ((2, 2, 0), (2, 0, 0)),
            (2, 2, 0),
            (2, 1, 0)
        ));
        let mut normal = MovingObject::new(2.5, 2.5, 0., Some(span.0));
        normal.ny = 1.75;
        scene.postupdate_with_traversal(&mut normal, true, None);
        assert_eq!(normal.current, Some(span.0));
        assert!(normal.collided_this_frame);
        let mut moving = MovingObject::new(2.5, 2.5, 0., Some(span.0));
        moving.ny = 1.75;
        scene.postupdate_with_traversal(&mut moving, true, Some(span));
        assert_eq!(moving.current, Some(span.1));
        assert!(!moving.collided_this_frame);
        let mut sideways = MovingObject::new(2.5, 2.5, 0., Some(span.0));
        sideways.nx = 1.75;
        scene.postupdate_with_traversal(&mut sideways, true, Some(span));
        assert_eq!(sideways.current, Some(span.0));
        assert!(sideways.collided_this_frame);
        let mut missing = MovingObject::new(2.5, 1.25, 0., Some(span.1));
        missing.ny = 0.75;
        scene.postupdate_with_traversal(&mut missing, true, Some(span));
        assert_eq!(missing.current, Some(span.1));
        assert!(missing.collided_this_frame);
    }
}
