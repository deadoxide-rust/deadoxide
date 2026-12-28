//! zombie.iso.objects.IsoMannequin: so far its MannequinZone only.
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, R};
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::zones::vehicle_zone::direction_property;
use crate::zombie::iso::zones::zone::Zone;

/// zombie.iso.objects.IsoMannequin.MannequinZone: how the mannequins inside the zone are dressed and posed.
#[derive(Clone, Debug, PartialEq)]
pub struct MannequinZone {
    pub zone: Zone,
    /// -1 when the zone does not say.
    pub female: i32,
    pub dir: Option<IsoDirections>,
    pub mannequin_script: Option<String>,
    pub pose: Option<String>,
    pub skin: Option<String>,
    pub outfit: Option<String>,
}

impl MannequinZone {
    /// zombie.iso.objects.IsoMannequin.MannequinZone(String, String, int, int, int, int, int, KahluaTable)
    pub fn new(zone: Zone, properties: Option<&TableRef>) -> R<Self> {
        let mut z = MannequinZone {
            zone,
            female: -1,
            dir: None,
            mannequin_script: None,
            pose: None,
            skin: None,
            outfit: None,
        };
        if let Some(p) = properties {
            if let Object::Boolean(b) = KahluaTableImpl::rawget(p, &Object::str("Female"))? {
                z.female = i32::from(b);
            }
            z.dir = direction_property(p)?;
            z.outfit = string_property(p, "Outfit")?;
            z.mannequin_script = string_property(p, "Script")?;
            z.skin = string_property(p, "Skin")?;
            z.pose = string_property(p, "Pose")?;
        }
        Ok(z)
    }
}

/// `properties.rawget(key) instanceof String s`: anything else leaves the field alone.
pub fn string_property(properties: &TableRef, key: &str) -> R<Option<String>> {
    match KahluaTableImpl::rawget(properties, &Object::str(key))? {
        Object::String(_) => KahluaTableImpl::rawget_str(properties, key),
        _ => Ok(None),
    }
}
