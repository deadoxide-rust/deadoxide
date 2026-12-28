//! zombie.buildingRooms.PlayerRoomsFile: the save's `player_buildings.bin`.
use crate::java_nio::{read_string, ByteBuffer};

/// A room of a building the player defined: level, name and rectangles (x, y, w, h).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerRoom {
    pub level: i32,
    pub name: String,
    pub rects: Vec<(i32, i32, i32, i32)>,
}

/// zombie.buildingRooms.PlayerRoomsFile
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerRoomsFile {
    /// zombie.buildingRooms.RemovedBuilding: x, y, z of a map building the player removed
    pub removed_buildings: Vec<(i32, i32, i32)>,
    /// Each building's rooms, in file order (the original puts an "emptyoutside" room in the building's own list)
    pub buildings: Vec<Vec<PlayerRoom>>,
}

impl PlayerRoomsFile {
    /// zombie.buildingRooms.PlayerRoomsFile.load(ByteBuffer). `Err` is the exception `load()` logs; what was read
    /// before it stays.
    pub fn load(&mut self, data: &[u8]) -> Result<(), String> {
        let mut bb = ByteBuffer::wrap_slice_buffer(data);
        if bb.get_bytes(4)? != b"PRBG" {
            return Err("java.io.IOException: not magic".into());
        }
        if bb.get_int()? != 1 {
            return Ok(());
        }
        for _ in 0..bb.get_short()? {
            self.removed_buildings
                .push((bb.get_int()?, bb.get_int()?, bb.get_int()?));
        }
        for _ in 0..bb.get_short()? {
            let mut rooms = Vec::new();
            for _ in 0..bb.get_short()? {
                let mut room = PlayerRoom {
                    level: i32::from(bb.get()?),
                    name: read_string(&mut bb)?,
                    rects: Vec::new(),
                };
                for _ in 0..bb.get_short()? {
                    room.rects.push((
                        bb.get_int()?,
                        bb.get_int()?,
                        i32::from(bb.get_short()?),
                        i32::from(bb.get_short()?),
                    ));
                }
                rooms.push(room);
            }
            self.buildings.push(rooms);
        }
        Ok(())
    }
}
