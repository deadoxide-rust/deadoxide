//! Package `zombie.worldMap.streets`: the named streets of the world map (`streets.xml`), their lookup, picking and
//! drawing. NOT PORTED: the editor (EditStreetsV1, EditStreetV1, WorldMapStreetsXML.write, renderStreetLines,
//! renderOverlappedChunks, IWorldMapStreetListener beyond the combined map's dirty flag) and the deprecated
//! `WorldMapStreet.splitAtOccludedIntersections` (no caller).
pub mod street_lookup;
pub mod street_points;
pub mod street_render_data;
pub mod world_map_street;
pub mod world_map_streets;
