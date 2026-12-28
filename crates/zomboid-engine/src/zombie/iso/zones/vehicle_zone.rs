//! zombie.iso.zones.VehicleZone: a zone of type "Vehicle" or "ParkingStall" (`objects.lua`), where vehicles spawn.
use super::zone::Zone;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, R};
use crate::zombie::iso::iso_directions::{IsoDirections, VALUES};

/// zombie.iso.zones.VehicleZone (a `Zone` with the direction and flags).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleZone {
    pub zone: Zone,
    pub dir: Option<IsoDirections>,
    pub flags: i16,
}

/// zombie.iso.IsoDirections.valueOf (Enum.valueOf) of a zone's `Direction` property, when it is a string.
pub fn direction_property(properties: &TableRef) -> R<Option<IsoDirections>> {
    let Object::String(_) = KahluaTableImpl::rawget(properties, &Object::str("Direction"))? else {
        return Ok(None);
    };
    let s = KahluaTableImpl::rawget_str(properties, "Direction")?.unwrap_or_default();
    match VALUES.into_iter().find(|d| d.name() == s) {
        Some(d) => Ok(Some(d)),
        None => Err(Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(format!("No enum constant zombie.iso.IsoDirections.{s}")),
        }),
    }
}

impl VehicleZone {
    /// zombie.iso.zones.VehicleZone.VZF_FaceDirection
    pub const VZF_FACE_DIRECTION: i16 = 1;

    /// zombie.iso.zones.VehicleZone(String, String, int, int, int, int, int, KahluaTable)
    pub fn new(zone: Zone, properties: Option<&TableRef>) -> R<Self> {
        let mut z = VehicleZone {
            zone,
            dir: None,
            flags: 0,
        };
        if let Some(p) = properties {
            z.dir = direction_property(p)?;
            if KahluaTableImpl::rawget_bool(p, "FaceDirection")? {
                z.flags |= Self::VZF_FACE_DIRECTION;
            }
        }
        Ok(z)
    }

    /// zombie.iso.zones.VehicleZone.isFaceDirection
    pub fn is_face_direction(&self) -> bool {
        self.flags & Self::VZF_FACE_DIRECTION != 0
    }
}
