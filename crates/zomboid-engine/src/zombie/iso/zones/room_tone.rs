/// zombie.iso.zones.RoomTone: the ambient sound of the room or building at a square (`roomtones.lua`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomTone {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub enum_value: Option<String>,
    pub entire_building: bool,
}
