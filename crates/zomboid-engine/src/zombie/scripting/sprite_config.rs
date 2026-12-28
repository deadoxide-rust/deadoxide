//! zombie.scripting.entity.components.spriteconfig.SpriteConfigScript and the sprite marking of
//! zombie.entity.components.spriteconfig.SpriteConfigManager.
use std::collections::HashSet;

use super::script_parser::Block;
use crate::java;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::world::version_hash::VersionHash;

/// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.TileScript
#[derive(Clone, Debug, PartialEq)]
pub struct TileScript {
    pub tile_name: Option<String>,
    pub is_empty_space: bool,
    pub blocks_square: bool,
}
/// One `row = ...` line: tiles along x.
pub type XRow = Vec<TileScript>;
/// One `layer { }`: rows along y.
pub type ZLayer = Vec<XRow>;

/// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.FaceScript
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FaceScript {
    pub face_name: String,
    pub face_id: usize,
    pub total_width: usize,
    pub total_height: usize,
    pub layers: Vec<ZLayer>,
    /// `lightsourceOffsetX`, `lightsourceOffsetY`, `lightsourceOffsetZ`
    pub lightsource_offset: [i32; 3],
}

/// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript: which tiles make up a buildable/world entity,
/// per facing, and how the built object behaves.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteConfigScript {
    pub faces: [Option<FaceScript>; 6],
    pub is_single_face: bool,
    pub is_multi_tile: bool,
    pub is_valid: bool,
    pub all_tile_names: Vec<String>,
    pub is_prop: bool,
    pub corner_sprite: Option<String>,
    pub health: i32,
    pub skill_base_health: i32,
    pub is_thumpable: bool,
    pub light_radius: i32,
    pub lightsource_item: Option<String>,
    pub lightsource_fuel: Option<String>,
    pub debug_item: Option<String>,
    pub lightsource_tag_item: Option<Vec<String>>,
    pub break_sound: String,
    pub dont_need_frame: bool,
    pub need_window_frame: bool,
    pub is_pole: bool,
    pub previous_stage: Vec<String>,
    pub bonus_health: i32,
    pub on_create: Option<String>,
    pub on_is_valid: Option<String>,
    pub timed_action_on_is_valid: Option<String>,
    pub need_to_be_against_wall: bool,
    pub can_be_padlocked: bool,
}

impl Default for SpriteConfigScript {
    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript(): the field initialisers
    fn default() -> Self {
        SpriteConfigScript {
            faces: Default::default(),
            is_single_face: false,
            is_multi_tile: false,
            is_valid: false,
            all_tile_names: Vec::new(),
            is_prop: false,
            corner_sprite: None,
            health: -1,
            skill_base_health: 20,
            is_thumpable: true,
            light_radius: 0,
            lightsource_item: None,
            lightsource_fuel: None,
            debug_item: None,
            lightsource_tag_item: None,
            break_sound: "BreakObject".to_string(),
            dont_need_frame: false,
            need_window_frame: false,
            is_pole: false,
            previous_stage: Vec::new(),
            bonus_health: 0,
            on_create: None,
            on_is_valid: None,
            timed_action_on_is_valid: None,
            need_to_be_against_wall: false,
            can_be_padlocked: false,
        }
    }
}

/// zombie.entity.components.spriteconfig.SpriteConfigManager.GetFaceIdForString
pub fn get_face_id_for_string(face: &str) -> Option<usize> {
    let eq = |s: &str| java::equals_ignore_case(face, s);
    if eq("n") || eq("single") {
        Some(0)
    } else if eq("n_open") {
        Some(4)
    } else if eq("e") {
        Some(3)
    } else if eq("s") {
        Some(2)
    } else if eq("w") {
        Some(1)
    } else if eq("w_open") {
        Some(5)
    } else {
        None
    }
}

impl SpriteConfigScript {
    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.load: reads the `face` blocks of a
    /// `component SpriteConfig` block. Loading a second body adds to the first, as in the original, which also reads the
    /// block's values again after each child: the previous stages are there once per face.
    pub fn load(&mut self, block: &Block) {
        for child in &block.children {
            if java::equals_ignore_case(&child.r#type, "face") && !self.is_single_face {
                // A face block without an id throws in the original (child.id is null).
                let id = child.id.as_deref().unwrap_or("");
                let Some(face_id) = get_face_id_for_string(id) else {
                    continue;
                };
                let mut face = FaceScript {
                    face_name: id.to_string(),
                    face_id,
                    ..FaceScript::default()
                };
                Self::load_face(&mut face, child);
                self.faces[face_id] = Some(face);
                if java::equals_ignore_case(id, "single") {
                    self.is_single_face = true;
                }
            }
            self.load_values(block);
        }
        self.check_scripts();
    }

    fn load_values(&mut self, block: &Block) {
        let eq = java::equals_ignore_case;
        for value in &block.values {
            let (k, v) = (java::trim(value.get_key()), java::trim(value.get_value()));
            let text = || Some(v.to_string());
            if eq(k, "health") {
                self.health = pz_math::try_parse_int(Some(v), -1);
            } else if eq(k, "isProp") {
                self.is_prop = eq(v, "true");
            } else if eq(k, "skillBaseHealth") {
                self.skill_base_health = pz_math::try_parse_int(Some(v), 0);
            } else if eq(k, "lightRadius") {
                self.light_radius = pz_math::try_parse_int(Some(v), 10);
            } else if eq(k, "lightsourceItem") {
                if v.contains("tags") {
                    let tags = v.replace("tags[", "").replace(']', "");
                    let tags = java::split_char(&tags, ';').into_iter();
                    let tags = tags.map(|t| java::trim(t).to_string());
                    self.lightsource_tag_item = Some(tags.collect());
                } else {
                    self.lightsource_item = text();
                }
            } else if eq(k, "lightsourceFuel") {
                self.lightsource_fuel = text();
            } else if eq(k, "debugItem") {
                self.debug_item = text();
            } else if eq(k, "OnCreate") {
                self.on_create = text();
            } else if eq(k, "OnIsValid") {
                self.on_is_valid = text();
            } else if eq(k, "TimedActionOnIsValid") {
                self.timed_action_on_is_valid = text();
            } else if eq(k, "isThumpable") {
                self.is_thumpable = eq(v, "true");
            } else if eq(k, "breakSound") {
                self.break_sound = v.to_string();
            } else if eq(k, "corner") {
                self.corner_sprite = text();
            } else if eq(k, "dontNeedFrame") {
                self.dont_need_frame = eq(v, "true");
            } else if eq(k, "needWindowFrame") {
                self.need_window_frame = eq(v, "true");
            } else if eq(k, "isPole") {
                self.is_pole = eq(v, "true");
            } else if eq(k, "needToBeAgainstWall") {
                self.need_to_be_against_wall = eq(v, "true");
            } else if eq(k, "canBePadlocked") {
                self.can_be_padlocked = eq(v, "true");
            } else if eq(k, "previousStage") {
                let stages = java::split_char(v, ';').into_iter();
                self.previous_stage.extend(stages.map(str::to_string));
            } else if eq(k, "bonusHealth") {
                self.bonus_health = pz_math::try_parse_int(Some(v), 0);
            }
        }
    }

    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.loadFace: rows directly inside the face, or
    /// one layer per `layer` block.
    fn load_face(face: &mut FaceScript, block: &Block) {
        let layer = Self::load_layer(block);
        if !layer.is_empty() {
            face.layers.push(layer);
        } else {
            for value in &block.values {
                let (k, v) = (java::trim(value.get_key()), java::trim(value.get_value()));
                for (i, name) in ["lightOffsetX", "lightOffsetY", "lightOffsetZ"]
                    .iter()
                    .enumerate()
                {
                    if java::equals_ignore_case(k, name) {
                        face.lightsource_offset[i] = java::parse_int(v).unwrap_or(0);
                    }
                }
            }
            for child in &block.children {
                if java::equals_ignore_case(&child.r#type, "layer") {
                    face.layers.push(Self::load_layer(child));
                }
            }
        }
    }

    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.loadLayer: `row = tile tile ...`, where
    /// `true`/`false` stand for an empty cell that does or does not block its square.
    fn load_layer(block: &Block) -> ZLayer {
        let mut layer = ZLayer::new();
        for value in &block.values {
            if !java::equals_ignore_case(java::trim(value.get_key()), "row") {
                continue;
            }
            let val = java::trim(value.get_value());
            // java.lang.String.split("\\s+") of a trimmed string; an empty string gives one empty tile name.
            let tiles: Vec<&str> = if val.is_empty() {
                vec![""]
            } else {
                val.split(char::is_whitespace)
                    .filter(|t| !t.is_empty())
                    .collect()
            };
            let row = tiles
                .into_iter()
                .map(|t| {
                    if java::equals_ignore_case(t, "true") || java::equals_ignore_case(t, "false") {
                        TileScript {
                            tile_name: None,
                            is_empty_space: true,
                            blocks_square: java::equals_ignore_case(t, "true"),
                        }
                    } else {
                        TileScript {
                            tile_name: Some(t.to_string()),
                            is_empty_space: false,
                            blocks_square: true,
                        }
                    }
                })
                .collect();
            layer.push(row);
        }
        layer
    }

    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.checkScripts: sizes, the list of all tile
    /// names, and validity (at least one face, no tile named twice).
    fn check_scripts(&mut self) {
        if self.is_single_face {
            for f in &mut self.faces {
                if f.as_ref().is_some_and(|f| f.face_id != 0) {
                    *f = None;
                }
            }
        }
        let (mut has_face, mut has_duplicates, mut face_count) = (false, false, 0);
        for face in self.faces.iter_mut().flatten() {
            has_face = true;
            face_count += 1;
            for layer in &face.layers {
                face.total_height = face.total_height.max(layer.len());
                for row in layer {
                    face.total_width = face.total_width.max(row.len());
                    for tile in row {
                        if let Some(name) = &tile.tile_name {
                            if self.all_tile_names.contains(name) {
                                has_duplicates = true;
                            } else {
                                self.all_tile_names.push(name.clone());
                            }
                        }
                    }
                }
            }
            if face_count > 1 || face.total_height > 1 || face.total_width > 1 {
                self.is_multi_tile = true;
            }
        }
        if has_face && !has_duplicates {
            self.is_valid = true;
        }
    }
}

impl SpriteConfigScript {
    /// zombie.scripting.entity.components.spriteconfig.SpriteConfigScript.getVersion: the owner's name, validity, and
    /// (when valid) every face's name, layer count and each layer's rows and tiles. `name` is `ComponentScript.getName`,
    /// the owning entity's script name.
    pub fn get_version(&self, name: &str, hash: &mut VersionHash) {
        hash.add(name);
        hash.add(if self.is_valid { "true" } else { "false" });
        if self.is_valid {
            for face in self.faces.iter().flatten() {
                hash.add(&face.face_name);
                hash.add(&face.layers.len().to_string());
                for layer in &face.layers {
                    hash.add(&layer.len().to_string());
                    for row in layer {
                        hash.add(&row.len().to_string());
                        for tile in row {
                            if let Some(tile_name) = &tile.tile_name {
                                hash.add(tile_name);
                            }
                            hash.add(if tile.is_empty_space { "true" } else { "false" });
                            hash.add(if tile.blocks_square { "true" } else { "false" });
                        }
                    }
                }
            }
        }
    }
}

/// zombie.entity.components.spriteconfig.SpriteConfigManager.InitScriptsPostTileDef: marks every tile of every valid
/// SpriteConfig with the `EntityScript` flag and its entity's name. `entities` are (entity name, its SpriteConfig) in
/// `ScriptManager.getAllGameEntities()` order. An entity that names a sprite already claimed is skipped as a whole,
/// but the sprites it claimed before the clash stay claimed. Returns the names of skipped entities.
pub fn init_scripts_post_tile_def(
    sm: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    entities: &[(String, Option<SpriteConfigScript>)],
) -> Vec<String> {
    let mut registered: HashSet<SpriteRef> = HashSet::new();
    let mut failed = Vec::new();
    let mut object_infos: HashSet<&str> = HashSet::new();
    'entity: for (name, config) in entities {
        let Some(config) = config else { continue };
        // parseSpriteConfigScript: invalid scripts and repeated entity names are errors.
        if !config.is_valid || !object_infos.insert(name.as_str()) {
            failed.push(name.clone());
            continue;
        }
        let mut sprites = Vec::new();
        for s in &config.all_tile_names {
            let spr = sm.get_sprite(s);
            if !registered.insert(spr) {
                failed.push(name.clone());
                continue 'entity;
            }
            sprites.push(spr);
        }
        for spr in sprites {
            let p = &mut sm.sprite_mut(spr).properties;
            p.set_str(alias, "EntityScriptName", name, true);
            p.set(IsoFlagType::EntityScript);
            p.create_key_set();
        }
    }
    failed
}
