//! zombie.iso.MetaTracker (`metadata.bin`), with the two classes it loads: zombie.iso.Helicopter
//! (the part a save keeps) and the alarm list of zombie.AmbientStreamManager (zombie.iso.Alarm).
//!
//! The rest of the helicopter, with the single-player branch of its `load`, is in `helicopter.rs`. What is proved here
//! is the dedicated-server run of the original.
use crate::java_nio::{ByteBuffer, ByteBufferWriter};

/// zombie.iso.Helicopter.State
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelicopterState {
    Arriving,
    Hovering,
    Searching,
    Leaving,
}

impl HelicopterState {
    /// `State.values()[ordinal]`: `ArrayIndexOutOfBoundsException` outside 0..4.
    pub fn from_ordinal(i: i32) -> Result<Self, String> {
        Ok(match i {
            0 => HelicopterState::Arriving,
            1 => HelicopterState::Hovering,
            2 => HelicopterState::Searching,
            3 => HelicopterState::Leaving,
            _ => {
                return Err(format!(
                    "java.lang.ArrayIndexOutOfBoundsException: Index {i} out of bounds for length 4"
                ))
            }
        })
    }

    /// `name()`
    pub fn name(self) -> &'static str {
        match self {
            HelicopterState::Arriving => "Arriving",
            HelicopterState::Hovering => "Hovering",
            HelicopterState::Searching => "Searching",
            HelicopterState::Leaving => "Leaving",
        }
    }
}

/// zombie.iso.Helicopter: the saved fields, and the `flight`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Helicopter {
    pub state: Option<HelicopterState>,
    pub active: bool,
    pub x: f32,
    pub y: f32,
    pub flight: super::helicopter::Flight,
}

impl Helicopter {
    /// zombie.iso.Helicopter.load on a dedicated server: the active flag, the state ordinal, the position. A failure
    /// part-way keeps the fields read before it.
    pub fn load(&mut self, bb: &mut ByteBuffer, _world_version: i32) -> Result<(), String> {
        self.active = bb.get()? != 0;
        self.state = Some(HelicopterState::from_ordinal(bb.get_int()?)?);
        self.x = bb.get_float()?;
        self.y = bb.get_float()?;
        Ok(())
    }
}

/// zombie.iso.Alarm, the saved fields (the constructor's end time is replaced by `load`).
#[derive(Clone, Debug, PartialEq)]
pub struct Alarm {
    pub x: i32,
    pub y: i32,
    pub end_game_time: f32,
}

impl Alarm {
    /// zombie.iso.Alarm.load
    pub fn load(bb: &mut ByteBuffer, _world_version: i32) -> Result<Self, String> {
        let x = bb.get_int()?;
        let y = bb.get_int()?;
        let end_game_time = bb.get_float()?;
        Ok(Alarm {
            x,
            y,
            end_game_time,
        })
    }
}

/// zombie.AmbientStreamManager.load: a short count, then that many alarms appended to `alarm_list` as each is read.
pub fn ambient_stream_manager_load(
    alarm_list: &mut Vec<Alarm>,
    bb: &mut ByteBuffer,
    world_version: i32,
) -> Result<(), String> {
    let size = bb.get_short()?;
    for _ in 0..size.max(0) {
        alarm_list.push(Alarm::load(bb, world_version)?);
    }
    Ok(())
}

/// zombie.iso.MetaTracker.load over the bytes of `metadata.bin` (`None` is a missing file): the world version, then
/// the helicopter, then the ambient stream manager's alarms. The original logs a failure and keeps what was loaded;
/// this returns the error text.
pub fn load(
    data: Option<&[u8]>,
    helicopter: &mut Helicopter,
    alarm_list: &mut Vec<Alarm>,
) -> Result<(), String> {
    let Some(data) = data else {
        return Ok(());
    };
    let mut bb = ByteBuffer::wrap(data);
    let world_version = bb.get_int()?;
    helicopter.load(&mut bb, world_version)?;
    ambient_stream_manager_load(alarm_list, &mut bb, world_version)
}

/// zombie.iso.MetaTracker.save: the bytes of `metadata.bin` (Helicopter.save, then AmbientStreamManager.save).
pub fn save(helicopter: &Helicopter, alarm_list: &[Alarm]) -> Vec<u8> {
    let mut w = ByteBufferWriter::new();
    w.put_int(253);
    w.put(i8::from(helicopter.active));
    w.put_int(helicopter.state.map_or(0, |s| s as i32));
    w.put_float(helicopter.x);
    w.put_float(helicopter.y);
    w.put_short(alarm_list.len() as i16);
    for a in alarm_list {
        // Alarm.save
        w.put_int(a.x);
        w.put_int(a.y);
        w.put_float(a.end_game_time);
    }
    w.bytes().to_vec()
}
