//! zombie.tileDepth.TileGeometryFile: what `media/tileGeometry.txt` says of the tile sprites' surfaces. NOT PORTED here:
//! the geometries, CurtainOffset, and the depth flags (`zomboid_scene::fbo_render_info` reads those).
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::scripting::script_parser::{parse, Block};

/// ScriptParser.stripComments of a file whose comments are not nested, in one pass (the file has 6 MB).
fn strip_comments(source: &str) -> String {
    let mut clean = String::with_capacity(source.len());
    let mut tail = source;
    while let Some((before, comment)) = tail.split_once("/*") {
        clean.push_str(before);
        tail = comment.split_once("*/").map_or("", |(_, after)| after);
    }
    clean.push_str(tail);
    clean
}

/// zombie.tileDepth.TileGeometryManager.init and loadedTileDefinitions, for the game's own file (NOT PORTED: the mods').
/// Only a client does this (GameWindow.init), after the tile definitions.
pub fn load(
    root: &std::path::Path,
    sprites: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<(), String> {
    let file = root.join("media/tileGeometry.txt");
    let text = match crate::vfs::read(&file) {
        Ok(text) => text,
        // TileGeometryFile.read ignores a FileNotFoundException (the browser does not mount this file)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    init_sprite_properties(&String::from_utf8_lossy(&text), sprites, alias)?;
    // TileGeometryManager.init: the loaded mods' of their common folder, after the game's; one that does not parse is
    // the caller's to log and leaves the others
    let mut errors = Vec::new();
    for m in &crate::zombie::modding::loaded_mods::of(root).mods {
        let file = std::path::Path::new(&m.common_dir).join("media/tileGeometry.txt");
        if let Ok(text) = crate::vfs::read(&file) {
            let text = String::from_utf8_lossy(&text);
            let r = init_sprite_properties(&text, sprites, alias);
            errors.extend(r.err().map(|e| format!("{}: {e}", file.display())));
        }
    }
    match errors.is_empty() {
        true => Ok(()),
        false => Err(errors.join("; ")),
    }
}

/// zombie.tileDepth.TileGeometryManager.initSpriteProperties, for the game's own file `source`: each tile's
/// `ItemHeight` and `Surface` (TileGeometryFile.Tileset.initSpriteProperties) replace its sprite's.
fn init_sprite_properties(
    source: &str,
    sprites: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<(), String> {
    fn value<'a>(b: &'a Block, key: &str) -> Option<&'a str> {
        b.get_value(key).map(|v| v.get_value().trim())
    }
    let parsed = parse(&strip_comments(source));
    let block = parsed.children.first().ok_or("empty tileGeometry.txt")?;
    let version = value(block, "VERSION").ok_or("missing VERSION in tileGeometry.txt")?;
    if !matches!(version, "1" | "2") {
        return Err(format!("unknown tileGeometry.txt VERSION \"{version}\""));
    }
    for set in block.children.iter().filter(|b| b.r#type == "tileset") {
        let name = value(set, "name").ok_or("tileGeometry.txt: a tileset without name")?;
        for tile in set.children.iter().filter(|b| b.r#type == "tile") {
            let Some(p) = tile.children.iter().find(|b| b.r#type == "properties") else {
                continue;
            };
            let given = ["ItemHeight", "Surface"].map(|k| (k, value(p, k)));
            if given.iter().all(|(_, v)| v.is_none()) {
                continue;
            }
            let (col, row) = value(tile, "xy")
                .and_then(|v| v.split_once('x'))
                .and_then(|(c, r)| Some((c.parse::<i32>().ok()?, r.parse::<i32>().ok()?)))
                .ok_or("tileGeometry.txt: a tile without xy")?;
            let sprite = format!("{name}_{}", col + row * 8);
            let Some(r) = sprites.named_map.get(&sprite).copied() else {
                continue;
            };
            for (key, v) in given {
                if let Some(v) = v {
                    let p = &mut sprites.sprite_mut(r).properties;
                    p.set_str(alias, key, v, false);
                }
            }
        }
    }
    Ok(())
}
