//! zombie.scripting.entity.components.spriteconfig.SpriteOverlayConfigScript: the overlay styles of an entity, as far as
//! the world dictionary needs them (load, validity and `getVersion`).
use super::script_parser::Block;
use super::sprite_config::{get_face_id_for_string, TileScript, XRow, ZLayer};
use crate::java::{self, JavaHashMap};
use crate::zombie::world::version_hash::VersionHash;

/// zombie.scripting.entity.components.spriteconfig.SpriteOverlayConfigScript.FaceScript
#[derive(Clone, Debug, PartialEq, Default)]
pub struct FaceScript {
    pub face_name: String,
    pub face_id: usize,
    pub total_width: usize,
    pub total_height: usize,
    pub layers: Vec<ZLayer>,
}

/// zombie.scripting.entity.components.spriteconfig.SpriteOverlayConfigScript.OverlayStyle. `progress` stays 0: the
/// original's `loadFaces` never assigns it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct OverlayStyle {
    pub style_name: String,
    pub progress: i32,
    pub faces: [Option<FaceScript>; 6],
    pub is_single_face: bool,
    pub is_multi_tile: bool,
    pub is_valid: bool,
    pub all_tile_names: Vec<String>,
}

/// zombie.scripting.entity.components.spriteconfig.SpriteOverlayConfigScript
#[derive(Clone, Debug, Default)]
pub struct SpriteOverlayConfigScript {
    /// `allStyles`, a HashMap keyed by "<style>_<progress>".
    pub all_styles: JavaHashMap<OverlayStyle>,
    pub all_style_names: Vec<String>,
    pub is_valid: bool,
}

impl PartialEq for SpriteOverlayConfigScript {
    fn eq(&self, other: &Self) -> bool {
        self.is_valid == other.is_valid
            && self.all_style_names == other.all_style_names
            && self.all_styles.iter().eq(other.all_styles.iter())
    }
}

impl SpriteOverlayConfigScript {
    /// zombie.scripting.entity.components.spriteconfig.SpriteOverlayConfigScript.load
    pub fn load(&mut self, block: &Block) {
        for child in &block.children {
            if java::equals_ignore_case(&child.r#type, "style") {
                self.load_style(child.id.as_deref().unwrap_or("null"), child);
            }
        }
        self.check_scripts();
    }

    /// SpriteOverlayConfigScript.loadStyle: one style per `progress N` child.
    fn load_style(&mut self, style_name: &str, block: &Block) {
        for child in &block.children {
            if child.r#type == "progress" {
                // Integer.parseInt(child.id) throws on a bad id; the script would then fail to load (PLACEHOLDER: skip).
                let Some(progress) = child.id.as_deref().and_then(java::parse_int) else {
                    continue;
                };
                let key = format!("{style_name}_{progress}");
                if self.all_styles.contains_key(&key) {
                    continue; // DebugType.General.error("Duplicate style name and progress (not allowed)")
                }
                self.load_faces(&key, child);
            }
        }
    }

    /// SpriteOverlayConfigScript.loadFaces
    fn load_faces(&mut self, style_name: &str, block: &Block) {
        let mut style = OverlayStyle {
            style_name: style_name.to_string(),
            ..OverlayStyle::default()
        };
        for child in &block.children {
            if java::equals_ignore_case(&child.r#type, "face") && !style.is_single_face {
                let id = child.id.as_deref().unwrap_or("");
                let Some(face_id) = get_face_id_for_string(id) else {
                    continue; // "Cannot find face for: ..."
                };
                let mut face = FaceScript {
                    face_name: id.to_string(),
                    face_id,
                    ..FaceScript::default()
                };
                Self::load_face(&mut face, child);
                style.faces[face_id] = Some(face);
                if java::equals_ignore_case(id, "single") {
                    style.is_single_face = true;
                }
            }
            // else: "Unknown block ... in entity iso script" (logged only)
        }
        self.all_styles.put(style_name.to_string(), style);
    }

    /// SpriteOverlayConfigScript.loadFace
    fn load_face(face: &mut FaceScript, block: &Block) {
        let layer = Self::load_layer(block);
        if !layer.is_empty() {
            face.layers.push(layer);
        } else {
            for child in &block.children {
                if java::equals_ignore_case(&child.r#type, "layer") {
                    face.layers.push(Self::load_layer(child));
                }
            }
        }
    }

    /// SpriteOverlayConfigScript.loadLayer
    fn load_layer(block: &Block) -> ZLayer {
        let mut layer = ZLayer::new();
        for value in &block.values {
            if !java::equals_ignore_case(java::trim(value.get_key()), "row") {
                continue;
            }
            let val = java::trim(value.get_value());
            let names: Vec<&str> = if val.is_empty() {
                vec![""]
            } else {
                val.split(char::is_whitespace)
                    .filter(|t| !t.is_empty())
                    .collect()
            };
            let row: XRow = names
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

    /// SpriteOverlayConfigScript.checkScripts
    fn check_scripts(&mut self) {
        for style in self.all_styles.values_mut() {
            if style.is_single_face {
                for f in &mut style.faces {
                    if f.as_ref().is_some_and(|f| f.face_id != 0) {
                        *f = None;
                    }
                }
            }
            let mut has_face = false;
            let mut face_count = 0;
            for face in style.faces.iter_mut().flatten() {
                has_face = true;
                face_count += 1;
                for layer in &face.layers {
                    face.total_height = face.total_height.max(layer.len());
                    for row in layer {
                        face.total_width = face.total_width.max(row.len());
                        for tile in row {
                            if let Some(name) = &tile.tile_name {
                                if !style.all_tile_names.contains(name) {
                                    style.all_tile_names.push(name.clone());
                                }
                            }
                        }
                    }
                }
                if face_count > 1 || face.total_height > 1 || face.total_width > 1 {
                    style.is_multi_tile = true;
                }
            }
            if has_face {
                style.is_valid = true;
            }
        }
        self.is_valid = true;
        let mut names = Vec::new();
        for style in self.all_styles.values() {
            names.push(style.style_name.clone());
            if !style.is_valid {
                self.is_valid = false;
            }
        }
        self.all_style_names.extend(names);
    }

    /// SpriteOverlayConfigScript.getVersion: the owner's name, validity, then (when valid) every style in HashMap order:
    /// its name, progress, and each face's name, layers, rows and tiles. `name` is `ComponentScript.getName`.
    pub fn get_version(&self, name: &str, hash: &mut VersionHash) {
        hash.add(name);
        hash.add(if self.is_valid { "true" } else { "false" });
        if self.is_valid {
            for style in self.all_styles.values() {
                hash.add(&style.style_name);
                hash.add(&style.progress.to_string());
                for face in style.faces.iter().flatten() {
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
}
