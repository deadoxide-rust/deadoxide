//! zombie.iso.IsoWorld: so far the tile-definition loading part of `init`.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::properties::fascia_edge::FasciaEdge;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::sprite::iso_sprite::{self, RL_DEFAULT, RL_FLOOR};
use crate::zombie::iso::sprite::iso_sprite_grid::IsoSpriteGrid;
use crate::zombie::iso::sprite::iso_sprite_manager::{GridRef, IsoSpriteManager, SpriteRef};
use crate::zombie::iso::sprite::sprite_grid_parse_data::SpriteGridParseData;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::util::string_utils;

/// zombie.iso.IsoWorld.TDEF_FILE_MAGIC
const TDEF_FILE_MAGIC: &[u8; 4] = b"tdef";

/// zombie.iso.IsoWorld.TILE_DEFINITIONS_*: the vanilla files (under `media/`, in `tile_definitions/` since 42.23) in the
/// order `IsoWorld.init` loads them, with their file numbers (-1 = patch file).
pub const VANILLA_TILE_DEFINITION_FILES: [(&str, i32); 7] = [
    ("tile_definitions/newtiledefinitions.tiles", 1),
    ("tile_definitions/tiledefinitions_erosion.tiles", 2),
    ("tile_definitions/tiledefinitions_overlays.tiles", 4),
    ("tile_definitions/tiledefinitions_b42chunkcaching.tiles", 5),
    (
        "tile_definitions/tiledefinitions_noiseworks.patch.tiles",
        -1,
    ),
    ("tile_definitions/jumbo_trees_big.tiles", 6),
    ("tile_definitions/jumbo_trees.tiles", 8),
];

/// Byte cursor with the semantics of `IsoWorld.readInt(InputStream)` / `readString(InputStream, StringBuilder)`.
struct In<'a> {
    b: &'a [u8],
    p: usize,
}
impl In<'_> {
    /// zombie.iso.IsoWorld.readInt: little-endian; EOFException at end of data.
    fn read_int(&mut self) -> Result<i32, String> {
        let s = self
            .b
            .get(self.p..self.p + 4)
            .ok_or("java.io.EOFException")?;
        self.p += 4;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    /// zombie.iso.IsoWorld.readString: bytes up to '\n' as Latin-1 chars; `None` (Java null) at end of data with nothing read.
    fn read_string(&mut self) -> Result<Option<String>, String> {
        let mut out = String::new();
        loop {
            match self.b.get(self.p) {
                None => return Ok(if out.is_empty() { None } else { Some(out) }),
                Some(b'\n') => {
                    self.p += 1;
                    return Ok(Some(out));
                }
                Some(b'\r') => {
                    return Err("java.lang.IllegalStateException: \\r\\n unsupported".into())
                }
                Some(c) => {
                    out.push(*c as char);
                    self.p += 1;
                }
            }
        }
    }
    /// `readString(...).trim()`: a null string is the NullPointerException the original runs into.
    fn read_trimmed(&mut self) -> Result<String, String> {
        Ok(java::trim(
            &self
                .read_string()?
                .ok_or("java.lang.NullPointerException")?,
        )
        .to_string())
    }
}

fn parse_int(s: &str) -> Result<i32, String> {
    java::parse_int(s)
        .ok_or_else(|| format!("java.lang.NumberFormatException: For input string: \"{s}\""))
}

fn header(input: &mut In, filename: &str, file_number: i32) -> Result<(i32, i32, i32), String> {
    let max_tilesets_per_file = if file_number == 1 { 1024 } else { 512 };
    let max_tiles_per_tileset = if file_number == 1 { 1024 } else { 512 };
    if input.b.get(..4) != Some(TDEF_FILE_MAGIC) {
        return Err("java.io.IOException: not magic".into());
    }
    input.p = 4;
    let version = input.read_int()?;
    if version != 1 {
        return Err(format!(
            "{filename}: invalid version {version}, must be from 1 to 1"
        ));
    }
    let num_tilesheets = input.read_int()?;
    if num_tilesheets < 0 || num_tilesheets > max_tilesets_per_file {
        return Err(format!("{filename}: invalid number of tilesets {num_tilesheets}, must be from 0 to {max_tilesets_per_file}"));
    }
    Ok((num_tilesheets, max_tilesets_per_file, max_tiles_per_tileset))
}

/// One tileset header as both loading passes read it.
struct Tileset {
    name: String,
    image_name: Option<String>,
    tileset_number: i32,
    n_tiles: i32,
}
fn tileset(
    input: &mut In,
    filename: &str,
    max_sets: i32,
    max_tiles: i32,
) -> Result<Tileset, String> {
    let name = input.read_trimmed()?;
    let image_name = input.read_string()?;
    let _w_tiles = input.read_int()?;
    let _h_tiles = input.read_int()?;
    let tileset_number = input.read_int()?;
    if tileset_number < 1 || tileset_number > max_sets {
        return Err(format!("{filename}: invalid tileset number {tileset_number}, must be from 1 to {max_sets} in {name}"));
    }
    let n_tiles = input.read_int()?;
    if n_tiles < 0 || n_tiles > max_tiles {
        return Err(format!("{filename}: invalid number of tiles {n_tiles}, must be from 0 to {max_tiles} in {name}"));
    }
    Ok(Tileset {
        name,
        image_name,
        tileset_number,
        n_tiles,
    })
}

/// The tile-definition state of `IsoWorld` (`PropertyValueMap`, `tileImages`) and the lookups built after loading.
#[derive(Default, Debug, PartialEq)]
pub struct TileDefinitions {
    /// zombie.iso.IsoWorld.PropertyValueMap: every value seen for each property, in first-seen order.
    pub property_value_map: BTreeMap<String, Vec<String>>,
    seen: HashSet<(String, String)>,
    /// zombie.iso.IsoWorld.tileImages
    pub tile_images: Vec<Option<String>>,
    /// zombie.iso.CellLoader.glassRemovedWindowSpriteMap: glass-removed sprite -> intact window sprite.
    pub glass_removed_window_sprite_map: HashMap<SpriteRef, SpriteRef>,
    /// zombie.iso.CellLoader.openWindowSpriteMap: open sprite -> closed window sprite.
    pub open_window_sprite_map: HashMap<SpriteRef, SpriteRef>,
    /// zombie.iso.CellLoader.smashedWindowSpriteMap: smashed sprite -> intact window sprite.
    pub smashed_window_sprite_map: HashMap<SpriteRef, SpriteRef>,
}

impl TileDefinitions {
    /// Count payload allocations without assuming a platform-specific hash
    /// table or allocator layout. Map node/control overhead is excluded.
    fn allocated_payload_bytes(&self) -> usize {
        use std::mem::size_of;
        size_of::<Self>()
            + self
                .property_value_map
                .iter()
                .map(|(k, values)| {
                    size_of::<(String, Vec<String>)>()
                        + k.capacity()
                        + values.capacity() * size_of::<String>()
                        + values.iter().map(String::capacity).sum::<usize>()
                })
                .sum::<usize>()
            + self
                .seen
                .iter()
                .map(|(k, v)| size_of::<(String, String)>() + k.capacity() + v.capacity())
                .sum::<usize>()
            + self.tile_images.capacity() * size_of::<Option<String>>()
            + self
                .tile_images
                .iter()
                .flatten()
                .map(String::capacity)
                .sum::<usize>()
            + (self.glass_removed_window_sprite_map.len() + self.smashed_window_sprite_map.len())
                * size_of::<(SpriteRef, SpriteRef)>()
    }

    /// zombie.iso.IsoWorld.LoadTileDefinitionsPropertyStrings: first pass, collects the value strings of every property.
    /// `Err` is the exception the original logs and swallows; what was read before it stays.
    pub fn load_tile_definitions_property_strings(
        &mut self,
        data: &[u8],
        filename: &str,
        file_number: i32,
    ) -> Result<(), String> {
        let mut input = In { b: data, p: 0 };
        let (num_tilesheets, max_sets, max_tiles) = header(&mut input, filename, file_number)?;
        for _ in 0..num_tilesheets {
            let ts = tileset(&mut input, filename, max_sets, max_tiles)?;
            self.tile_images.push(ts.image_name);
            for _ in 0..ts.n_tiles {
                let n_props = input.read_int()?;
                for _ in 0..n_props {
                    let prop = input.read_trimmed()?;
                    let val = input.read_trimmed()?;
                    // `values.contains(val)` of the original, without the linear scan.
                    if self.seen.insert((prop.clone(), val.clone())) {
                        self.property_value_map.entry(prop).or_default().push(val);
                    } else {
                        self.property_value_map.entry(prop).or_default();
                    }
                }
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoWorld.SetCustomPropertyValues: values the engine sets itself and therefore must be registered.
    /// `Err` where the original would hit a NullPointerException because the tile files never mention the property.
    pub fn set_custom_property_values(&mut self) -> Result<(), String> {
        let m = &mut self.property_value_map;
        fn add(m: &mut BTreeMap<String, Vec<String>>, k: &str, v: &str) -> Result<(), String> {
            m.get_mut(k)
                .ok_or_else(|| {
                    format!("java.lang.NullPointerException: PropertyValueMap.get(\"{k}\")")
                })?
                .push(v.to_string());
            Ok(())
        }
        add(m, "WindowN", "WindowN")?;
        add(m, "WindowW", "WindowW")?;
        add(m, "DoorWallN", "DoorWallN")?;
        add(m, "DoorWallW", "DoorWallW")?;
        add(m, "WallSE", "WallSE")?;
        let offsets: Vec<String> = (-96..=96).map(|i: i32| i.to_string()).collect();
        for k in ["Noffset", "Soffset", "Woffset", "Eoffset"] {
            m.insert(k.to_string(), offsets.clone());
        }
        for v in ["5", "6", "7", "8"] {
            add(m, "tree", v)?;
        }
        add(m, pt::RED_LIGHT, "0")?;
        add(m, pt::GREEN_LIGHT, "0")?;
        add(m, pt::BLUE_LIGHT, "0")?;
        for i in 0..=96 {
            let value = i.to_string();
            for k in ["ItemHeight", "Surface"] {
                let values = m.get_mut(k).ok_or_else(|| {
                    format!("java.lang.NullPointerException: PropertyValueMap.get(\"{k}\")")
                })?;
                if !values.contains(&value) {
                    values.push(value.clone());
                }
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoWorld.GenerateTilePropertyLookupTables
    pub fn generate_tile_property_lookup_tables(
        &mut self,
        alias: &mut TilePropertyAliasMap,
        entity_script_names: &[String],
    ) {
        alias.generate(&self.property_value_map, entity_script_names);
        self.property_value_map.clear();
        self.seen.clear();
    }

    /// zombie.iso.IsoWorld.loadedTileDefinitions: window sprite lookups, railings never cut away, and the
    /// `HasLightOnSprite` flag for sprites that have a textured `<tileset>_on_<index>` twin.
    /// `has_texture` answers `!sprite.hasNoTextures()` for a sprite's texture name.
    /// The managers the original notifies afterwards (sprite models, depth textures, geometry, attachments) are not ported.
    pub fn loaded_tile_definitions(
        &mut self,
        spr_man: &mut IsoSpriteManager,
        alias: &TilePropertyAliasMap,
        has_texture: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        self.glass_removed_window_sprite_map.clear();
        self.open_window_sprite_map.clear();
        self.smashed_window_sprite_map.clear();
        let all: Vec<SpriteRef> = spr_man.named_map.values().copied().collect();
        for sprite in all {
            let props = &spr_man.sprite(sprite).properties;
            if props.has(F::windowW) || props.has(F::windowN) {
                for (key, map) in [
                    (
                        pt::GLASS_REMOVED_OFFSET,
                        &mut self.glass_removed_window_sprite_map,
                    ),
                    (pt::OPEN_TILE_OFFSET, &mut self.open_window_sprite_map),
                    (pt::SMASHED_TILE_OFFSET, &mut self.smashed_window_sprite_map),
                ] {
                    let Some(val) = spr_man.sprite(sprite).properties.get(alias, key) else {
                        continue;
                    };
                    let offset = pz_math::try_parse_int(Some(val), 0);
                    if offset != 0 {
                        if let Some(sprite2) =
                            iso_sprite::get_sprite_offset(spr_man, sprite, offset)?
                        {
                            map.insert(sprite2, sprite);
                        }
                    }
                }
            }
            let s = spr_man.sprite(sprite);
            let railing = s
                .name
                .as_deref()
                .is_some_and(|n| n.starts_with("fixtures_railings_01"));
            // Java concatenates a null tilesetName as the text "null".
            let on_name = format!(
                "{}_on_{}",
                s.tileset_name.as_deref().unwrap_or("null"),
                s.tile_sheet_index
            );
            let lit = spr_man.named_map.get(&on_name).is_some_and(|r| {
                spr_man
                    .sprite(*r)
                    .texture_name
                    .as_deref()
                    .is_some_and(has_texture)
            });
            let s = spr_man.sprite_mut(sprite);
            if railing {
                s.properties.set(F::NeverCutaway);
            }
            if lit {
                s.properties.set(F::HasLightOnSprite);
            } else {
                s.properties.unset(F::HasLightOnSprite);
            }
        }
        Ok(())
    }
}

/// The tile-definition part of zombie.iso.IsoWorld.init, one method per step, in the original's order (what
/// `loadedTileDefinitions` does after `ScriptManager.PostTileDefinitions` is `TileDefinitions::loaded_tile_definitions`).
#[derive(Default)]
pub struct TileDefinitionLoad {
    pub sprites: IsoSpriteManager,
    pub alias: TilePropertyAliasMap,
    pub tile_definitions: TileDefinitions,
    /// The exceptions the original logs and goes on
    pub log: Vec<String>,
}

impl TileDefinitionLoad {
    /// zombie.iso.sprite.IsoSpriteManager.Dispose: no sprite is left; IsoWorld's own tables are new.
    pub fn new() -> Self {
        TileDefinitionLoad {
            sprites: IsoSpriteManager::new(),
            ..Default::default()
        }
    }

    /// The steps up to the missing-tile sprite with the game's own files and the loaded mods' (`loadModTileDefs`).
    fn vanilla(
        root: &std::path::Path,
        scripts: &crate::zombie::scripting::script_manager::ScriptManager,
    ) -> Result<Self, String> {
        let mods = crate::zombie::modding::loaded_mods::of(root);
        let mut files: Vec<_> = VANILLA_TILE_DEFINITION_FILES
            .iter()
            .map(|(f, n)| (mods.path(root, &format!("media/{f}")), *f, *n))
            .collect();
        let of_mods = mods.tile_defs.iter();
        files.extend(of_mods.map(|(f, n)| (std::path::PathBuf::from(f), f.as_str(), *n)));
        let mut t = Self::new();
        for (path, name, n) in &files {
            t.property_strings(path, name, *n)?;
        }
        t.set_custom_property_values()?;
        t.generate_tile_property_lookup_tables(scripts);
        for (path, name, n) in &files {
            t.load_tile_definitions(path, name, *n)?;
        }
        t.register_fake_jumbo_tree();
        t.sprites.add_sprite("media/ui/missing-tile.png");
        Ok(t)
    }

    /// zombie.iso.IsoWorld.LoadTileDefinitionsPropertyStrings on a file. `Err`: the file cannot be read (which the
    /// original logs like any other exception; the caller decides).
    pub fn property_strings(
        &mut self,
        path: &std::path::Path,
        name: &str,
        file_number: i32,
    ) -> Result<(), String> {
        let data = crate::vfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let r = self
            .tile_definitions
            .load_tile_definitions_property_strings(&data, name, file_number);
        self.log.extend(r.err().map(|e| format!("{name}: {e}")));
        Ok(())
    }

    /// zombie.iso.IsoWorld.SetCustomPropertyValues
    pub fn set_custom_property_values(&mut self) -> Result<(), String> {
        self.tile_definitions.set_custom_property_values()
    }

    /// zombie.iso.IsoWorld.GenerateTilePropertyLookupTables, with the entity names of the loaded scripts.
    pub fn generate_tile_property_lookup_tables(
        &mut self,
        scripts: &crate::zombie::scripting::script_manager::ScriptManager,
    ) {
        let names: Vec<String> = scripts.entities.iter().map(|e| e.name.clone()).collect();
        self.tile_definitions
            .generate_tile_property_lookup_tables(&mut self.alias, &names);
    }

    /// zombie.iso.IsoWorld.LoadTileDefinitions on a file; `Err` as in `property_strings`.
    pub fn load_tile_definitions(
        &mut self,
        path: &std::path::Path,
        name: &str,
        file_number: i32,
    ) -> Result<(), String> {
        let data = crate::vfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let r = load_tile_definitions(&mut self.sprites, &self.alias, &data, name, file_number);
        self.log.extend(r.err().map(|e| format!("{name}: {e}")));
        Ok(())
    }

    /// zombie.iso.IsoWorld.registerFakeJumboTree(IsoSpriteManager.instance, 7)
    pub fn register_fake_jumbo_tree(&mut self) {
        register_fake_jumbo_tree(&mut self.sprites, &self.alias, 7);
    }

    /// zombie.scripting.ScriptManager.PostTileDefinitions: SpriteConfigManager.InitScriptsPostTileDef (the other
    /// collections' are empty). Whether every entity's SpriteConfig could be applied.
    pub fn post_tile_definitions(
        &mut self,
        scripts: &crate::zombie::scripting::script_manager::ScriptManager,
    ) -> bool {
        let entities: Vec<(
            String,
            Option<crate::zombie::scripting::sprite_config::SpriteConfigScript>,
        )> = scripts
            .entities
            .iter()
            .map(|e| (e.name.clone(), e.sprite_config.clone()))
            .collect();
        let failed = crate::zombie::scripting::sprite_config::init_scripts_post_tile_def(
            &mut self.sprites,
            &self.alias,
            &entities,
        );
        for name in &failed {
            self.log
                .push(format!("SpriteConfig of entity {name} not applied"));
        }
        failed.is_empty()
    }
}

/// zombie.iso.IsoWorld.getSpriteID
pub fn get_sprite_id(file_number: i32, tileset_number: i32, tile_index: i32) -> i32 {
    if file_number == 1 {
        (tileset_number - 1) * 1024 + tile_index
    } else {
        // Wrapping as Java ints do: the patch file is number -1.
        1048576i32
            .wrapping_add((file_number - 2).wrapping_mul(262144))
            .wrapping_add((tileset_number - 1) * 512)
            .wrapping_add(tile_index)
    }
}

/// zombie.iso.IsoWorld.registerFakeJumboTree
pub fn register_fake_jumbo_tree(
    spr_man: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    file_number: i32,
) {
    let r = spr_man.add_sprite_with_id("jumbo_tree_01_0", file_number * 512 * 512 + 6144);
    let spr = spr_man.sprite_mut(r);
    spr.name = Some("jumbo_tree_01_0".into());
    spr.set_tile_type(T::tree);
    spr.properties.set_str(alias, "tree", "4", true);
    spr.properties.unset(F::solid);
    spr.properties.set(F::blocksight);
}

/// zombie.iso.IsoWorld.LoadTileDefinitions: second pass, creates (or for `.patch.tiles` files, amends) one sprite per
/// tile and derives engine flags from the tile properties. `Err` is the exception the original logs and swallows:
/// loading of this file stops there and everything done before it stays.
pub fn load_tile_definitions(
    spr_man: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    data: &[u8],
    filename: &str,
    file_number: i32,
) -> Result<(), String> {
    let b_patch = filename.ends_with(".patch.tiles");
    let mut input = In { b: data, p: 0 };
    let (num_tilesheets, max_sets, max_tiles) = header(&mut input, filename, file_number)?;
    let face_names = ["N", "E", "S", "W"];
    let mut buffer: Vec<SpriteRef> = Vec::new();

    for _ in 0..num_tilesheets {
        let ts = tileset(&mut input, filename, max_sets, max_tiles)?;
        let name = ts.name.as_str();
        for m in 0..ts.n_tiles {
            let tile_name = format!("{name}_{m}");
            let r = if b_patch {
                match spr_man.named_map.get(&tile_name) {
                    Some(r) => *r,
                    None => {
                        let n_props = input.read_int()?;
                        for _ in 0..n_props {
                            input.read_string()?;
                            input.read_string()?;
                        }
                        continue;
                    }
                }
            } else {
                spr_man.add_sprite_with_id(
                    &tile_name,
                    get_sprite_id(file_number, ts.tileset_number, m),
                )
            };
            buffer.push(r);
            let spr = spr_man.sprite_mut(r);
            if !b_patch {
                spr.name = Some(tile_name.clone());
                spr.tileset_name = Some(name.to_string());
                spr.tile_sheet_index = m;
            }
            // A patched sprite always came from AddSprite(String, int) plus setName, so its name is set.
            let spr_name = spr
                .name
                .clone()
                .ok_or("java.lang.NullPointerException: spr.name")?;
            if spr_name.contains("damaged") || spr_name.contains("trash_") {
                spr.attached_floor = true;
                spr.properties.set_str(alias, "attachedFloor", "true", true);
            }
            if spr_name.starts_with("f_bushes") && m <= 31 {
                spr.is_bush = true;
                spr.attached_floor = true;
            }

            let n_props = input.read_int()?;
            for _ in 0..n_props {
                let prop_owned = input.read_trimmed()?;
                let prop = prop_owned.as_str();
                let mut val_owned = input.read_trimmed()?;
                let p = &mut spr.properties;
                let ty = T::from_string(prop);
                if ty != T::MAX {
                    if (spr.tile_type != T::doorW && spr.tile_type != T::doorN) || ty != T::wall {
                        spr.tile_type = ty;
                    }
                    if ty == T::doorW {
                        p.set(F::doorW);
                    } else if ty == T::doorN {
                        p.set(F::doorN);
                    }
                } else {
                    let val = val_owned.as_str();
                    match prop {
                        "firerequirement" | "fireRequirement" => {
                            spr.firerequirement = parse_int(val)?
                        }
                        "BurntTile" => spr.burnt_tile = Some(val.to_string()),
                        "FloorHeight" => {
                            if val == "OneThird" {
                                p.set(F::FloorHeightOneThird);
                            } else if val == "TwoThirds" {
                                p.set(F::FloorHeightTwoThirds);
                            }
                        }
                        _ => {
                            match prop {
                                "ForceAmbient" => spr.force_ambient = true,
                                "solidfloor" => spr.solidfloor = true,
                                "canBeRemoved" => spr.can_be_removed = true,
                                "attachedFloor" => spr.attached_floor = true,
                                "cutW" => spr.cut_w = true,
                                "cutN" => spr.cut_n = true,
                                "solid" => spr.solid = true,
                                "solidtrans" => spr.solid_trans = true,
                                "invisible" => spr.invisible = true,
                                "alwaysDraw" => spr.always_draw = true,
                                "FasciaEdge" => spr.fascia_edge = FasciaEdge::value_of(val),
                                "forceRender" => spr.force_render = true,
                                "MoveWithWind" => spr.move_with_wind = true,
                                "WindType" => spr.wind_type = parse_int(val)?,
                                "RenderLayer" => {}
                                "TreatAsWallOrder" => spr.treat_as_wall_order = true,
                                _ => {}
                            }
                            p.set_str(alias, prop, val, true);
                            match prop {
                                "RenderLayer" => {
                                    if val == "Default" {
                                        spr.render_layer = RL_DEFAULT;
                                    } else if val == "Floor" {
                                        spr.render_layer = RL_FLOOR;
                                    }
                                }
                                "WindowN" | "WindowW" => p.set_str(alias, prop, val, false),
                                _ => {}
                            }
                        }
                    }
                }

                if ty == T::tree {
                    if spr_name == "e_riverbirch_1_1" {
                        val_owned = "1".to_string();
                    }
                    p.set_str(alias, "tree", &val_owned, true);
                    p.set(F::blocksight);
                    let mut size = parse_int(&val_owned)?;
                    if name.starts_with("vegetation_trees") {
                        size = 4;
                    }
                    size = size.clamp(1, 4);
                    if size == 1 || size == 2 {
                        p.unset(F::blocksight);
                    }
                    p.set_str(alias, "MaterialType", "Wood_Solid", true);
                }
                let val = val_owned.as_str();

                if prop == "interior" && val == "false" {
                    p.set(F::exterior);
                }
                if prop == "HoppableN" {
                    p.set(F::collideN);
                    p.set(F::canPathN);
                    p.set(F::transparentN);
                }
                if prop == "HoppableW" {
                    p.set(F::collideW);
                    p.set(F::canPathW);
                    p.set(F::transparentW);
                }
                if prop == "WallN" {
                    p.set(F::collideN);
                    p.set(F::cutN);
                    spr.tile_type = T::wall;
                    spr.cut_n = true;
                    p.set_str(alias, "WallN", "", false);
                }

                if prop == "CantClimb" {
                    p.set(F::CantClimb);
                } else if java::equals_ignore_case(pt::CONTAINER, prop) {
                    p.set_str(alias, prop, val, false);
                } else {
                    match prop {
                        "WallNTrans" => {
                            p.set(F::collideN);
                            p.set(F::cutN);
                            p.set(F::transparentN);
                            spr.tile_type = T::wall;
                            spr.cut_n = true;
                            p.set_str(alias, "WallNTrans", "", false);
                        }
                        "WallW" => {
                            p.set(F::collideW);
                            p.set(F::cutW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                            p.set_str(alias, "WallW", "", false);
                        }
                        "windowN" => {
                            p.set_str(alias, "WindowN", "WindowN", true);
                            p.set(F::transparentN);
                            p.set_str(alias, "WindowN", "WindowN", false);
                        }
                        "windowW" => {
                            p.set_str(alias, "WindowW", "WindowW", true);
                            p.set(F::transparentW);
                            p.set_str(alias, "WindowW", "WindowW", false);
                        }
                        "cutW" => {
                            p.set(F::cutW);
                            spr.cut_w = true;
                        }
                        "cutN" => {
                            p.set(F::cutN);
                            spr.cut_n = true;
                        }
                        "WallWTrans" => {
                            p.set(F::collideW);
                            p.set(F::transparentW);
                            p.set(F::cutW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                            p.set_str(alias, "WallWTrans", "", false);
                        }
                        "DoorWallN" => {
                            p.set(F::cutN);
                            spr.cut_n = true;
                            p.set_str(alias, "DoorWallN", "", false);
                        }
                        "DoorWallNTrans" => {
                            p.set(F::cutN);
                            p.set(F::transparentN);
                            spr.cut_n = true;
                            p.set_str(alias, "DoorWallNTrans", "", false);
                        }
                        "DoorWallW" => {
                            p.set(F::cutW);
                            spr.cut_w = true;
                            p.set_str(alias, "DoorWallW", "", false);
                        }
                        "DoorWallWTrans" => {
                            p.set(F::cutW);
                            p.set(F::transparentW);
                            spr.cut_w = true;
                            p.set_str(alias, "DoorWallWTrans", "", false);
                        }
                        "WallNW" => {
                            p.set(F::collideN);
                            p.set(F::cutN);
                            p.set(F::collideW);
                            p.set(F::cutW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                            spr.cut_n = true;
                            p.set_str(alias, "WallNW", "", false);
                        }
                        "WallNWTrans" => {
                            p.set(F::collideN);
                            p.set(F::cutN);
                            p.set(F::collideW);
                            p.set(F::transparentN);
                            p.set(F::transparentW);
                            p.set(F::cutW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                            spr.cut_n = true;
                            p.set_str(alias, "WallNWTrans", "", false);
                        }
                        "WallSE" => {
                            p.set(F::cutW);
                            p.set(F::WallSE);
                            p.set_str(alias, "WallSE", "WallSE", true);
                            spr.cut_w = true;
                        }
                        "WindowW" => {
                            p.set(F::canPathW);
                            p.set(F::collideW);
                            p.set(F::cutW);
                            p.set(F::transparentW);
                            spr.tile_type = T::windowFW;
                            if p.has(F::HoppableW) {
                                p.unset(F::HoppableW);
                            }
                            spr.cut_w = true;
                        }
                        "WindowN" => {
                            p.set(F::canPathN);
                            p.set(F::collideN);
                            p.set(F::cutN);
                            p.set(F::transparentN);
                            spr.tile_type = T::windowFN;
                            if p.has(F::HoppableN) {
                                p.unset(F::HoppableN);
                            }
                            spr.cut_n = true;
                        }
                        "UnbreakableWindowW" => {
                            p.set(F::canPathW);
                            p.set(F::collideW);
                            p.set(F::cutW);
                            p.set(F::transparentW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                        }
                        "UnbreakableWindowN" => {
                            p.set(F::canPathN);
                            p.set(F::collideN);
                            p.set(F::cutN);
                            p.set(F::transparentN);
                            spr.tile_type = T::wall;
                            spr.cut_n = true;
                        }
                        "UnbreakableWindowNW" => {
                            p.set(F::cutN);
                            p.set(F::transparentN);
                            p.set(F::collideN);
                            p.set(F::collideW);
                            p.set(F::cutW);
                            spr.tile_type = T::wall;
                            spr.cut_w = true;
                            spr.cut_n = true;
                        }
                        "NoWallLighting" => p.set(F::NoWallLighting),
                        "ForceAmbient" => p.set(F::ForceAmbient),
                        _ => {}
                    }
                }

                if prop == "name" {
                    spr.parent_object_name = Some(val.to_string());
                }
            }

            let p = &mut spr.properties;
            if p.has_str(alias, pt::RED_LIGHT)
                || p.has_str(alias, pt::GREEN_LIGHT)
                || p.has_str(alias, pt::BLUE_LIGHT)
            {
                for k in [pt::RED_LIGHT, pt::GREEN_LIGHT, pt::BLUE_LIGHT] {
                    if !p.has_str(alias, k) {
                        p.set_str(alias, k, "0", true);
                    }
                }
            }
            p.create_key_set();
        }

        set_open_door_properties(spr_man, alias, name, &buffer);

        // Movable objects: sprites sharing GroupName + CustomName are the faces (or the grid cells) of one object.
        // The original keeps the groups in a HashMap; groups do not affect each other, so their order is irrelevant.
        let mut group_map: BTreeMap<String, Vec<SpriteRef>> = BTreeMap::new();
        for &r in &buffer {
            let sprx = spr_man.sprite_mut(r);
            if sprx.properties.has_str(alias, "StopCar") && sprx.tile_type != T::tree {
                sprx.tile_type = T::isMoveAbleObject;
            }
            let p = &sprx.properties;
            let custom = p.get(alias, pt::CUSTOM_NAME);
            let group = || {
                format!(
                    "{} {}",
                    p.get(alias, pt::GROUP_NAME).unwrap_or("null"),
                    custom.unwrap_or("null")
                )
            };
            if p.has_str(alias, "IsMoveAble") {
                if custom.is_some_and(|c| !c.is_empty()) && p.has_str(alias, pt::GROUP_NAME) {
                    group_map.entry(group()).or_default().push(r);
                }
            } else if p.has_str(alias, "SpriteGridPos")
                && !string_utils::is_null_or_whitespace(custom)
                && p.has_str(alias, pt::GROUP_NAME)
            {
                group_map.entry(group()).or_default().push(r);
            }
        }

        for members in group_map.values() {
            let grid_pos = |r: SpriteRef| spr_man.sprite(r).properties.get(alias, "SpriteGridPos");
            let test_is_sprite_grid = |r: SpriteRef| grid_pos(r).is_some_and(|v| v != "None");
            let is_sprite_grid = test_is_sprite_grid(members[0]);
            let mut is_valid = true;
            let mut face_map: [Vec<SpriteRef>; 4] = Default::default();
            for &current in members {
                if is_sprite_grid != test_is_sprite_grid(current) {
                    is_valid = false;
                    break;
                }
                match spr_man.sprite(current).properties.get(alias, pt::FACING) {
                    None => is_valid = false,
                    Some(face) => match face_names.iter().position(|f| *f == face) {
                        Some(i) => face_map[i].push(current),
                        None => is_valid = false,
                    },
                }
                if !is_valid {
                    break;
                }
            }
            if !is_valid {
                continue;
            }

            if is_sprite_grid {
                let mut spr_count = 0usize;
                let mut grids: [Option<IsoSpriteGrid>; 4] = Default::default();
                let mut parse = SpriteGridParseData::default();
                'faces: for (i, direction) in face_map.iter().enumerate() {
                    if direction.is_empty() {
                        continue;
                    }
                    if spr_count == 0 {
                        spr_count = direction.len();
                    }
                    if spr_count != direction.len() {
                        is_valid = false;
                        break;
                    }
                    parse.clear();
                    for &mem in direction {
                        let props = &spr_man.sprite(mem).properties;
                        let pos = props.get(alias, "SpriteGridPos").unwrap_or("");
                        let parts = java_split_comma(pos);
                        if parts.len() < 2 || parts.len() > 3 {
                            is_valid = false;
                            break 'faces;
                        }
                        let x = parse_int(parts[0])?;
                        let y = parse_int(parts[1])?;
                        let mut sprite_grid_z = 0;
                        if parts.len() == 3 {
                            sprite_grid_z = parse_int(parts[2])?;
                        }
                        if let Some(level) = props.get(alias, "SpriteGridLevel") {
                            sprite_grid_z = parse_int(level)?;
                            if sprite_grid_z < 0 {
                                is_valid = false;
                                break 'faces;
                            }
                        }
                        let level_data = parse
                            .get_or_create_level(sprite_grid_z)
                            .ok_or("java.lang.IndexOutOfBoundsException: SpriteGrid level")?;
                        if level_data.xy_to_sprite.contains_key(pos) {
                            is_valid = false;
                            break 'faces;
                        }
                        level_data.xy_to_sprite.insert(pos.to_string(), mem);
                        level_data.width = level_data.width.max(x + 1);
                        level_data.height = level_data.height.max(y + 1);
                        let (w, h) = (level_data.width, level_data.height);
                        parse.width = parse.width.max(w);
                        parse.height = parse.height.max(h);
                    }
                    if !parse.is_valid() {
                        is_valid = false;
                        break;
                    }
                    let mut grid =
                        IsoSpriteGrid::new(parse.width, parse.height, parse.levels.len() as i32);
                    for level_data in &parse.levels {
                        for (posx, sprite) in &level_data.xy_to_sprite {
                            let parts = java_split_comma(posx);
                            grid.set_sprite(
                                parse_int(parts[0])?,
                                parse_int(parts[1])?,
                                level_data.z,
                                *sprite,
                            );
                        }
                    }
                    if !grid.validate() {
                        is_valid = false;
                        break;
                    }
                    grids[i] = Some(grid);
                }

                if is_valid && spr_count != 0 {
                    let refs: Vec<Option<GridRef>> = grids
                        .into_iter()
                        .map(|g| g.map(|g| spr_man.add_grid(g)))
                        .collect();
                    for ix in 0..face_names.len() {
                        let Some(grid) = refs[ix] else { continue };
                        let cells: Vec<SpriteRef> = spr_man
                            .grid(grid)
                            .get_sprites()
                            .iter()
                            .flatten()
                            .copied()
                            .collect();
                        for member in cells {
                            spr_man.sprite_mut(member).sprite_grid = Some(grid);
                            for j in 0..face_names.len() {
                                let Some(other) = refs[j].filter(|_| j != ix) else {
                                    continue;
                                };
                                let anchor = spr_man
                                    .grid(other)
                                    .get_anchor_sprite()
                                    .ok_or("java.lang.NullPointerException: anchorSprite")?;
                                let d = spr_man.sprite(anchor).tile_sheet_index
                                    - spr_man.sprite(member).tile_sheet_index;
                                spr_man.sprite_mut(member).properties.set_str(
                                    alias,
                                    &format!("{}offset", face_names[j]),
                                    &d.to_string(),
                                    true,
                                );
                            }
                        }
                    }
                }
            } else if members.len() <= 4 {
                if face_map.iter().any(|f| f.len() > 1) {
                    continue;
                }
                let index_of =
                    |r: SpriteRef| buffer.iter().position(|b| *b == r).map_or(-1, |i| i as i32);
                for &current in members {
                    for (face_name, direction) in face_names.iter().zip(&face_map) {
                        if let Some(&first) = direction.first().filter(|f| **f != current) {
                            let d = index_of(first) - index_of(current);
                            spr_man.sprite_mut(current).properties.set_str(
                                alias,
                                &format!("{face_name}offset"),
                                &d.to_string(),
                                true,
                            );
                        }
                    }
                }
            }
        }
        buffer.clear();
    }
    Ok(())
}

/// java.lang.String.split(","): trailing empty strings are removed; an empty input gives one empty string.
fn java_split_comma(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.split(',').collect();
    while v.len() > 1 && v.last().is_some_and(|x| x.is_empty()) {
        v.pop();
    }
    v
}

/// zombie.iso.IsoWorld.setOpenDoorProperties: marks which door sprites are the open state. Double and garage doors
/// say so by index; for a plain door the sprite two tiles further in the sheet is its open twin.
fn set_open_door_properties(
    spr_man: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    tilesheet_name: &str,
    sprites: &[SpriteRef],
) {
    for &r in sprites {
        let spr = spr_man.sprite(r);
        let ty = spr.tile_type;
        if (ty == T::doorN || ty == T::doorW) && !spr.properties.has(F::open) {
            if let Some(double_door) = spr.properties.get(alias, pt::DOUBLE_DOOR) {
                if pz_math::try_parse_int(Some(double_door), -1) >= 5 {
                    spr_man.sprite_mut(r).properties.set(F::open);
                }
            } else if let Some(garage_door) = spr.properties.get(alias, pt::GARAGE_DOOR) {
                if pz_math::try_parse_int(Some(garage_door), -1) >= 4 {
                    spr_man.sprite_mut(r).properties.set(F::open);
                }
            } else if let Some(&open) = spr_man
                .named_map
                .get(&format!("{tilesheet_name}_{}", spr.tile_sheet_index + 2))
            {
                let open_sprite = spr_man.sprite_mut(open);
                open_sprite.tile_type = ty;
                open_sprite
                    .properties
                    .set(if ty == T::doorN { F::doorN } else { F::doorW });
                open_sprite.properties.set(F::open);
            }
        }
    }
}

/// zombie.iso.IsoWorld: the loaded world's tables. So far what `init` builds before the first cell is loaded:
/// tile definitions and the meta grid. Mods, scripts, Lua events, world generation and basements are not part of it yet.
pub struct IsoWorld {
    pub sprites: IsoSpriteManager,
    pub alias: TilePropertyAliasMap,
    pub tile_definitions: Arc<TileDefinitions>,
    pub meta_grid: crate::zombie::iso::iso_meta_grid::IsoMetaGrid,
    /// ScriptManager.instance, never changed after `ScriptManager.Load`.
    pub scripts: Arc<crate::zombie::scripting::script_manager::ScriptManager>,
    /// Basements.getInstance().basementPlacements: what the chunks made from now on are built with
    pub basement_placements: Vec<crate::zombie::basements::BasementPlacement>,
    /// Problems the original would log and continue past.
    pub log: Vec<String>,
}

/// Session-scoped interning of immutable loaded metadata. Weak entries ensure
/// that this index never extends the lifetime of a world's asset payload.
/// Exact comparisons permit independent parsing, error handling and RNG draws.
#[derive(Clone, Default)]
pub struct SharedWorldMetadata(Arc<Mutex<SharedWorldMetadataInner>>);

#[derive(Default)]
struct SharedWorldMetadataInner {
    headers: HashMap<(Arc<str>, i32, i32), Weak<super::lot_header::LotHeader>>,
    tile_definitions: Weak<TileDefinitions>,
    sprites: Vec<Weak<crate::zombie::iso::sprite::iso_sprite::IsoSprite>>,
    stats: SharedWorldMetadataStats,
}

/// Cumulative duplicate payload bytes avoided by interning within a session.
/// This is allocation accounting, not a process RSS measurement; excludes
/// cache/index and allocator overhead, as well as temporary parse allocations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedWorldMetadataStats {
    pub shared_header_count: usize,
    pub shared_header_bytes: usize,
    pub shared_tile_definitions_bytes: usize,
    pub header_mismatches: usize,
    pub tile_definition_mismatches: usize,
}

impl SharedWorldMetadata {
    /// Offers the headers and sprites of the menu session's load to the worlds that `IsoWorld::share_metadata` joins
    /// later.
    pub fn offer_menu(&self, load: &mut crate::zombie::lua::world_init_host::WorldLoad) {
        let mut cache = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(grid) = &mut load.meta_grid {
            grid.share_static_headers(&mut cache.headers);
        }
        if let Some(Ok(tables)) = load.chunk_tables.borrow_mut().as_mut() {
            tables.sprites.share_sprites(&mut cache.sprites);
        }
    }

    pub fn stats(&self) -> SharedWorldMetadataStats {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).stats
    }
}

impl IsoWorld {
    /// Share only finalized static data between independently initialized
    /// worlds, and the sprites that are equal (one a world changes later becomes
    /// its own again). Metagrid rooms/buildings/zones are mutable: they remain
    /// local to the originating world.
    pub fn share_metadata(&mut self, shared: &SharedWorldMetadata) {
        let mut cache = shared.0.lock().unwrap_or_else(|p| p.into_inner());
        let (count, bytes, mismatches) = self.meta_grid.share_static_headers(&mut cache.headers);
        cache.stats.shared_header_count += count;
        cache.stats.shared_header_bytes += bytes;
        cache.stats.header_mismatches += mismatches;
        self.sprites.share_sprites(&mut cache.sprites);
        if let Some(existing) = cache.tile_definitions.upgrade() {
            if existing.as_ref() == self.tile_definitions.as_ref() {
                if !Arc::ptr_eq(&existing, &self.tile_definitions) {
                    cache.stats.shared_tile_definitions_bytes +=
                        self.tile_definitions.allocated_payload_bytes();
                    self.tile_definitions = existing;
                }
            } else {
                cache.stats.tile_definition_mismatches += 1;
            }
        } else {
            cache.tile_definitions = Arc::downgrade(&self.tile_definitions);
        }
    }

    /// zombie.iso.IsoWorld.init, the ported part: the tile-definition sequence, then `IsoMetaGrid.Create` and the procedural basements for
    /// `game_map` (`Core.gameMap`). `has_texture` answers whether a texture of that name exists (always false on a
    /// dedicated server). `rand` is `Rand`.
    pub fn init<R: crate::java::JavaRandom>(
        root: &std::path::Path,
        game_map: &str,
        has_texture: &dyn Fn(&str) -> bool,
        alarm: &crate::zombie::iso::iso_meta_grid::AlarmSettings,
        // `WorldGenParams.getSeed()`; `None` skips the procedural basements (used by probes of the bare grid).
        world_seed: Option<i64>,
        rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<R>,
    ) -> Result<Self, String> {
        Self::init_with_worldgen_bounds(
            root,
            game_map,
            has_texture,
            alarm,
            world_seed,
            (-250, -250, 250, 250),
            None,
            rand,
        )
    }

    /// Load only the tile definitions (`IsoSpriteManager` + `TilePropertyAliasMap`) without building a meta grid.
    pub fn load_tile_sprites(
        root: &std::path::Path,
        scripts: &crate::zombie::scripting::script_manager::ScriptManager,
    ) -> Result<(IsoSpriteManager, TilePropertyAliasMap), String> {
        let t = TileDefinitionLoad::vanilla(root, scripts)?;
        Ok((t.sprites, t.alias))
    }

    /// zombie.iso.IsoWorld.init over a meta grid (and a ScriptManager, None: `ScriptManager.Load` runs here) an earlier
    /// load of the same world already made (the menu session's GameLoadingState): the tile-definition part runs
    /// (`load_tile_definition_tables`), the meta grid's steps do not.
    pub fn from_loaded(
        root: &std::path::Path,
        scripts: Option<Arc<crate::zombie::scripting::script_manager::ScriptManager>>,
        meta_grid: crate::zombie::iso::iso_meta_grid::IsoMetaGrid,
        has_texture: &dyn Fn(&str) -> bool,
    ) -> Result<Self, String> {
        let scripts = match scripts {
            Some(s) => s,
            None => Arc::new(crate::zombie::scripting::script_manager::ScriptManager::load(root)?),
        };
        let (sprites, alias, tile_definitions, log) =
            Self::load_tile_definition_tables(root, &scripts, has_texture)?;
        Ok(IsoWorld {
            sprites,
            alias,
            tile_definitions: Arc::new(tile_definitions),
            meta_grid,
            scripts,
            basement_placements: Vec::new(),
            log,
        })
    }

    /// The tile-definition part of zombie.iso.IsoWorld.init (the same sequence as `init_with_worldgen_bounds`, without
    /// the meta grid): property strings, `SetCustomPropertyValues`, the lookup tables (entity names of the already
    /// loaded `scripts`), every file's sprites, the fake jumbo tree, the missing-tile sprite,
    /// `ScriptManager.PostTileDefinitions` and `loadedTileDefinitions`. Returns what the original would log too.
    pub fn load_tile_definition_tables(
        root: &std::path::Path,
        scripts: &crate::zombie::scripting::script_manager::ScriptManager,
        has_texture: &dyn Fn(&str) -> bool,
    ) -> Result<
        (
            IsoSpriteManager,
            TilePropertyAliasMap,
            TileDefinitions,
            Vec<String>,
        ),
        String,
    > {
        let mut t = TileDefinitionLoad::vanilla(root, scripts)?;
        t.post_tile_definitions(scripts);
        t.tile_definitions
            .loaded_tile_definitions(&mut t.sprites, &t.alias, has_texture)?;
        Ok((t.sprites, t.alias, t.tile_definitions, t.log))
    }

    /// zombie.iso.IsoMetaGrid.CreateStep1: extend authored map bounds with saved WorldGenParams. `scripts`:
    /// ScriptManager.instance when `ScriptManager.Load` already ran, else (None) it runs here.
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn init_with_worldgen_bounds<R: crate::java::JavaRandom>(
        root: &std::path::Path,
        game_map: &str,
        has_texture: &dyn Fn(&str) -> bool,
        alarm: &crate::zombie::iso::iso_meta_grid::AlarmSettings,
        world_seed: Option<i64>,
        world_gen_bounds: (i32, i32, i32, i32),
        scripts: Option<Arc<crate::zombie::scripting::script_manager::ScriptManager>>,
        rand: &mut crate::zombie::core::random::rand_abstract::RandAbstract<R>,
    ) -> Result<Self, String> {
        use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
        let media = root.join("media");
        // ScriptManager.Load runs before the world loads; entity names become the values of "EntityScriptName".
        let scripts = match scripts {
            Some(s) => s,
            None => Arc::new(crate::zombie::scripting::script_manager::ScriptManager::load(root)?),
        };
        let (sprites, alias, tile_definitions, mut log) =
            Self::load_tile_definition_tables(root, &scripts, has_texture)?;

        let mut meta_grid = IsoMetaGrid::default();
        let dirs = IsoMetaGrid::lot_directories(&media, game_map);
        meta_grid.create_step1(&media, &dirs, world_gen_bounds)?;
        log.extend(meta_grid.load_all_cells(&mut |n| rand.next(n), &mut |_, _| Vec::new()));
        // Two closures over one generator: draws happen strictly one after another.
        let cell = std::cell::RefCell::new(rand);
        meta_grid.create_step2(alarm, &mut |n| cell.borrow_mut().next(n), &mut |a, b| {
            cell.borrow_mut().next_range(a, b)
        });
        // Basements.beforeLoadMetaGrid (new world: no map_basements.bin yet).
        let mut basement_placements = Vec::new();
        if let Some(seed) = world_seed {
            let b = crate::zombie::basements::Basements::before_load_meta_grid(
                &media,
                &mut meta_grid,
                &dirs,
                seed,
            )?;
            log.extend(b.log);
            basement_placements = b.basement_placements;
        }
        Ok(IsoWorld {
            sprites,
            alias,
            tile_definitions: Arc::new(tile_definitions),
            meta_grid,
            scripts,
            basement_placements,
            log,
        })
    }
}

#[cfg(test)]
mod shared_metadata_tests {
    use super::*;
    use crate::zombie::iso::{
        iso_meta_grid::IsoMetaGrid, lot_header::LotHeader, map_files::MapFiles, room_def::RoomDef,
    };
    use std::path::Path;

    fn world(intensity: u8, tile: &str) -> IsoWorld {
        let mut grid = IsoMetaGrid::default();
        let mut map = MapFiles::new("fixture", Path::new("fixture"), 0);
        let mut header = LotHeader::new(0, 0);
        header.tiles_used.push(tile.into());
        header.set_zombie_intensity(1, intensity);
        map.info_headers
            .insert("0_0.lotheader".into(), Arc::new(header));
        grid.map_files.push(map);
        grid.room_defs.push(RoomDef::new(0, "livingroom".into()));
        let mut definitions = TileDefinitions::default();
        definitions.tile_images.push(Some(tile.to_owned()));
        IsoWorld {
            sprites: IsoSpriteManager::new(),
            alias: TilePropertyAliasMap::default(),
            tile_definitions: Arc::new(definitions),
            meta_grid: grid,
            scripts: Default::default(),
            basement_placements: Vec::new(),
            log: Vec::new(),
        }
    }

    #[test]
    fn identical_metadata_shares_allocations_but_runtime_state_remains_local() {
        let cache = SharedWorldMetadata::default();
        let mut a = world(7, "tile_0");
        let mut b = world(7, "tile_0");
        a.share_metadata(&cache);
        assert_eq!(cache.stats(), SharedWorldMetadataStats::default());
        b.share_metadata(&cache);
        let key = "0_0.lotheader";
        let ha = &a.meta_grid.map_files[0].info_headers[key];
        let hb = &b.meta_grid.map_files[0].info_headers[key];
        assert!(Arc::ptr_eq(ha, hb));
        assert!(Arc::ptr_eq(&a.tile_definitions, &b.tile_definitions));
        let stats = cache.stats();
        assert_eq!(stats.shared_header_count, 1);
        assert!(stats.shared_header_bytes >= 1024);
        assert!(stats.shared_tile_definitions_bytes > 0);
        assert_eq!(stats.header_mismatches, 0);
        assert_eq!(stats.tile_definition_mismatches, 0);
        // A later call must not count the same allocation twice.
        b.share_metadata(&cache);
        assert_eq!(cache.stats(), stats);
        // Room state and mutable header-index operations remain independent.
        a.meta_grid.room_defs[0].lights_active = true;
        b.meta_grid.room_defs[0].lights_active = false;
        assert_ne!(
            a.meta_grid.room_defs[0].lights_active,
            b.meta_grid.room_defs[0].lights_active
        );
        let mut local = b.meta_grid.map_files[0]
            .info_headers
            .remove(key)
            .expect("header");
        assert!(b.meta_grid.get_header(0, 0).is_none());
        assert_eq!(
            a.meta_grid
                .get_header(0, 0)
                .expect("other world header")
                .get_zombie_intensity(1),
            7
        );
        // Explicit pre-load mutation uses COW, so no shared asset is changed.
        Arc::make_mut(&mut local).set_zombie_intensity(1, 9);
        b.meta_grid.map_files[0]
            .info_headers
            .insert(key.into(), local);
        assert_eq!(
            a.meta_grid
                .get_header(0, 0)
                .expect("other header")
                .get_zombie_intensity(1),
            7
        );
        assert_eq!(
            b.meta_grid
                .get_header(0, 0)
                .expect("local header")
                .get_zombie_intensity(1),
            9
        );
    }

    #[test]
    fn differing_payloads_are_not_interned_and_cache_does_not_own_world_data() {
        let cache = SharedWorldMetadata::default();
        let mut a = world(7, "tile_0");
        let mut b = world(8, "tile_1");
        a.share_metadata(&cache);
        b.share_metadata(&cache);
        assert!(!Arc::ptr_eq(&a.tile_definitions, &b.tile_definitions));
        assert!(!Arc::ptr_eq(
            &a.meta_grid.map_files[0].info_headers["0_0.lotheader"],
            &b.meta_grid.map_files[0].info_headers["0_0.lotheader"]
        ));
        assert_eq!(cache.stats().header_mismatches, 1);
        assert_eq!(cache.stats().tile_definition_mismatches, 1);
        let header = Arc::downgrade(&a.meta_grid.map_files[0].info_headers["0_0.lotheader"]);
        let defs = Arc::downgrade(&a.tile_definitions);
        drop(a);
        assert!(header.upgrade().is_none() && defs.upgrade().is_none());
    }
}
