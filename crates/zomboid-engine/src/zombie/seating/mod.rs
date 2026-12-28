//! zombie.seating: where a character sits on each piece of furniture (`media/seating.txt` of the mods and of the game).
//! NOT PORTED: what writes the file and changes it (the tile geometry editor), the places next to the furniture
//! (`getAdjacentPosition`, that needs the clips of the player's model) and `getAnimationTrackFraction`.
use crate::java;
use crate::zombie::core::math::pz_math::{try_parse_float, try_parse_int};
use crate::zombie::scripting::script_parser::{self, Block};
use crate::zombie::util::string_utils::is_null_or_whitespace;

/// zombie.seating.SeatingFile.Position
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Position {
    pub id: String,
    pub translate: [f32; 3],
    pub properties: Vec<(String, String)>,
}

/// zombie.seating.SeatingFile.Tile
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tile {
    pub col: i32,
    pub row: i32,
    pub positions: Vec<Position>,
    pub properties: Vec<(String, String)>,
}

impl Tile {
    fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.positions.is_empty()
    }
}

/// zombie.seating.SeatingFile.Tileset
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tileset {
    pub name: String,
    pub tiles: Vec<Tile>,
}

impl Tileset {
    /// zombie.seating.SeatingFile.Tileset.getTile
    fn tile_index(&self, col: i32, row: i32) -> Option<usize> {
        self.tiles.iter().position(|t| t.col == col && t.row == row)
    }

    /// The place of a new tile: before the first one of a higher number.
    fn insert(&mut self, tile: Tile) {
        let number = |t: &Tile| t.col.wrapping_add(t.row.wrapping_mul(8));
        let later = |t: &Tile| number(t) > number(&tile);
        let index = self.tiles.iter().position(later);
        self.tiles.insert(index.unwrap_or(self.tiles.len()), tile);
    }

    /// zombie.seating.SeatingFile.Tileset.merge
    fn merge(&mut self, other: &Tileset) {
        for tile2 in &other.tiles {
            match self.tile_index(tile2.col, tile2.row) {
                Some(i) if !self.tiles[i].is_empty() => {}
                Some(i) => self.tiles[i] = tile2.clone(),
                None => self.insert(tile2.clone()),
            }
        }
    }
}

/// zombie.seating.SeatingFile, read
struct SeatingFile {
    tilesets: Vec<Tileset>,
    version: i32,
}

/// `HashMap.put`
fn put(properties: &mut Vec<(String, String)>, key: &str, value: &str) {
    match properties.iter_mut().find(|(k, _)| k == key) {
        Some(e) => e.1 = value.into(),
        None => properties.push((key.into(), value.into())),
    }
}

fn number(v: Option<&&str>) -> Result<i32, String> {
    v.and_then(|v| java::parse_int(v))
        .ok_or_else(|| "bad tile xy in seating.txt".into())
}

impl SeatingFile {
    /// zombie.seating.SeatingFile.parseFile. What was read before an error stays, as the original's does.
    fn parse(&mut self, total_file: &str) -> Result<(), String> {
        let block = script_parser::parse(&script_parser::strip_comments(total_file));
        let block = block.children.first().ok_or("NoSuchElementException")?;
        let version = block
            .get_value("VERSION")
            .ok_or("missing VERSION in seating.txt")?;
        let version = java::trim(version.get_value());
        self.version = try_parse_int(Some(version), -1);
        if !(1..=3).contains(&self.version) {
            return Err(format!("unknown seating.txt VERSION \"{version}\""));
        }
        for child in block.children.iter().filter(|c| c.r#type == "tileset") {
            let tileset = self.parse_tileset(child)?;
            self.tilesets.push(tileset);
        }
        Ok(())
    }

    /// zombie.seating.SeatingFile.parseTileset
    fn parse_tileset(&self, block: &Block) -> Result<Tileset, String> {
        let name = block.get_value("name").ok_or("tileset without a name")?;
        let mut tileset = Tileset {
            name: java::trim(name.get_value()).into(),
            tiles: Vec::new(),
        };
        for child in block.children.iter().filter(|c| c.r#type == "tile") {
            let tile = self.parse_tile(child)?;
            tileset.insert(tile);
        }
        Ok(tileset)
    }

    /// `trim().split(version < 3 ? "x" : "\\s+")`
    fn split<'a>(&self, v: &'a str) -> Vec<&'a str> {
        match self.version < 3 {
            true => java::trim(v).split('x').collect(),
            false => java::split_whitespace_regex(java::trim(v)),
        }
    }

    /// zombie.seating.SeatingFile.parseTile
    fn parse_tile(&self, block: &Block) -> Result<Tile, String> {
        let xy = block.get_value("xy").ok_or("tile without xy")?;
        let ss = self.split(xy.get_value());
        let first = i32::from(self.version == 1);
        let mut tile = Tile {
            col: number(ss.first())? - first,
            row: number(ss.get(1))? - first,
            ..Tile::default()
        };
        for child in &block.children {
            match child.r#type.as_str() {
                "position" => tile.positions.extend(self.parse_position(child)?),
                "properties" => {
                    parse_properties(child, &mut tile.properties);
                    if self.version < 3 {
                        self.properties_to_positions(&mut tile);
                    }
                }
                _ => {}
            }
        }
        Ok(tile)
    }

    /// zombie.seating.SeatingFile.parsePosition
    fn parse_position(&self, block: &Block) -> Result<Option<Position>, String> {
        let id = block.get_value("id").map(|v| v.get_value());
        let Some(id) = id.filter(|v| !is_null_or_whitespace(Some(v))) else {
            return Ok(None);
        };
        let mut position = Position {
            id: java::trim(id).into(),
            ..Position::default()
        };
        if let Some(v) = block.get_value("translate") {
            let ss = self.split(v.get_value());
            for (i, c) in position.translate.iter_mut().enumerate() {
                *c = self.parse_coord(ss.get(i).ok_or("ArrayIndexOutOfBoundsException")?);
            }
        }
        for child in block.children.iter().filter(|c| c.r#type == "properties") {
            parse_properties(child, &mut position.properties);
        }
        Ok(Some(position))
    }

    /// zombie.seating.SeatingFile.parseCoord
    fn parse_coord(&self, v: &str) -> f32 {
        match self.version < 3 {
            true => try_parse_float(Some(v), 0.0),
            false => try_parse_int(Some(v), 0) as f32 / 10000.0,
        }
    }

    /// zombie.seating.SeatingFile.propertiesToPositions
    fn properties_to_positions(&self, tile: &mut Tile) {
        let mut remove = |key: &str| {
            let i = tile.properties.iter().position(|(k, _)| k == key)?;
            Some(tile.properties.remove(i).1)
        };
        let found = [
            remove("translateX"),
            remove("translateY"),
            remove("translateZ"),
        ];
        if let [Some(x), Some(y), Some(z)] = &found {
            tile.positions.push(Position {
                id: "default".into(),
                translate: [x, y, z].map(|v| self.parse_coord(v)),
                properties: Vec::new(),
            });
        }
    }
}

/// zombie.seating.SeatingFile.parseProperties
fn parse_properties(block: &Block, properties: &mut Vec<(String, String)>) {
    for value in &block.values {
        let key = java::trim(value.get_key());
        if !key.is_empty() {
            put(properties, key, java::trim(value.get_value()));
        }
    }
}

/// zombie.seating.SeatingManager: `mergedTilesets`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeatingManager {
    tilesets: Vec<Tileset>,
}

impl SeatingManager {
    /// zombie.seating.SeatingManager.init of the texts of each `seating.txt`, the mods' first and the game's last: the
    /// first file with something for a tile wins it. The errors are the ones the original logs.
    pub fn init<'a>(files: impl IntoIterator<Item = &'a str>) -> (SeatingManager, Vec<String>) {
        let mut merged = SeatingManager::default();
        let mut errors = Vec::new();
        for text in files {
            let mut file = SeatingFile {
                tilesets: Vec::new(),
                version: 3,
            };
            errors.extend(file.parse(text).err());
            for tileset2 in &file.tilesets {
                let same = |t: &Tileset| t.name == tileset2.name;
                let i = merged.tilesets.iter().position(same).unwrap_or_else(|| {
                    merged.tilesets.push(Tileset {
                        name: tileset2.name.clone(),
                        tiles: Vec::new(),
                    });
                    merged.tilesets.len() - 1
                });
                merged.tilesets[i].merge(tileset2);
            }
        }
        (merged, errors)
    }

    /// zombie.seating.SeatingData.getTile
    pub fn tile(&self, tileset_name: &str, col: i32, row: i32) -> Option<&Tile> {
        let tileset = self.tilesets.iter().find(|t| t.name == tileset_name)?;
        tileset.tile_index(col, row).map(|i| &tileset.tiles[i])
    }

    /// zombie.seating.SeatingManager.getTilePositionCount
    pub fn get_tile_position_count(&self, tileset_name: &str, col: i32, row: i32) -> i32 {
        self.tile(tileset_name, col, row)
            .map_or(0, |t| t.positions.len() as i32)
    }

    /// zombie.seating.SeatingData.getPositionWithID
    pub fn get_position_with_id(
        &self,
        tileset_name: &str,
        col: i32,
        row: i32,
        id: &str,
    ) -> Option<&Position> {
        let tile = self.tile(tileset_name, col, row)?;
        let same = |p: &&Position| java::equals_ignore_case(&p.id, id);
        tile.positions.iter().find(same)
    }

    /// zombie.seating.SeatingManager.getFacingDirection: the id of the tile's first position, else what `facing` (the
    /// sprite's property) says, else south.
    pub fn get_facing_direction(
        &self,
        tileset_name: &str,
        col: i32,
        row: i32,
        facing: impl FnOnce() -> Option<String>,
    ) -> String {
        let tile = self.tile(tileset_name, col, row);
        let first = tile.and_then(|t| t.positions.first());
        let id = first.map(|p| p.id.clone());
        id.or_else(facing).unwrap_or_else(|| "S".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &str = "seating { VERSION = 3, tileset { name = chairs,
        /* chairs_9 */ tile { xy = 1 1, position { id = E, translate = 988 -1351 0,
            properties { BlockLeft = true, } } }
        tile { xy = 0 0, position { id = S, } } } }";
    const MOD: &str = "seating { VERSION = 2, tileset { name = chairs,
        tile { xy = 1x1, properties { translateX = 0.5, translateY = 1, translateZ = 2, } } } }";

    #[test]
    fn the_mods_file_wins_a_tile() {
        let (m, errors) = SeatingManager::init([MOD, GAME]);
        assert!(errors.is_empty());
        assert_eq!(m.get_tile_position_count("chairs", 1, 1), 1);
        let p = m.get_position_with_id("chairs", 1, 1, "DEFAULT").unwrap();
        assert_eq!(p.translate, [0.5, 1.0, 2.0]);
        assert_eq!(m.get_facing_direction("chairs", 0, 0, || None), "S");
        assert_eq!(
            m.get_facing_direction("chairs", 5, 0, || Some("W".into())),
            "W"
        );
        assert_eq!(m.get_tile_position_count("tables", 0, 0), 0);
    }

    #[test]
    fn the_games_file_alone() {
        let (m, _) = SeatingManager::init([GAME]);
        let p = m.get_position_with_id("chairs", 1, 1, "e").unwrap();
        assert_eq!(p.translate, [0.0988, -0.1351, 0.0]);
        assert_eq!(p.properties, [("BlockLeft".into(), "true".into())]);
    }
}
