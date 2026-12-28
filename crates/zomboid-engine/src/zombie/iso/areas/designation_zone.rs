//! zombie.iso.areas.DesignationZone: player-drawn zones (animal pens) as `map_meta.bin` stores them.
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;

/// The fields of one saved designation zone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesignationZone {
    pub id: f64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub h: i32,
    pub w: i32,
    pub zone_type: String,
    pub name: String,
    pub hour_last_seen: i32,
    /// Whether `DesignationZone.allZones` has it: the constructor leaves out a zone whose drawn id is taken, though
    /// `designationAnimalZoneList` always gets it. Only `allZones` is saved.
    pub in_all_zones: bool,
}

impl DesignationZone {
    /// zombie.iso.areas.DesignationZone.load, into `zones` (`DesignationZoneAnimal.designationAnimalZoneList`, in
    /// order): only "AnimalZone" becomes a zone, or changes the one that has its id; any other type is read and
    /// dropped. `DesignationZoneAnimal.check()` does nothing here: no square is loaded yet.
    pub fn load<R: JavaRandom>(
        input: &mut ByteBuffer,
        _world_version: i32,
        zones: &mut Vec<DesignationZone>,
        rand: &mut RandAbstract<R>,
    ) -> Result<(), String> {
        let id = input.get_double()?;
        let x = input.get_int()?;
        let y = input.get_int()?;
        let z = input.get_int()?;
        let h = input.get_int()?.clamp(0, 200);
        let w = input.get_int()?.clamp(0, 200);
        let zone_type = read_string(input)?;
        let name = read_string(input)?;
        let hour_last_seen = input.get_int()?;
        if zone_type != "AnimalZone" {
            return Ok(());
        }
        // Double.equals compares the bits
        let same = |a: f64, b: f64| a.to_bits() == b.to_bits();
        if let Some(zone) = zones.iter_mut().find(|zone| same(zone.id, id)) {
            zone.name = name;
            zone.w = w;
            zone.h = h;
            zone.hour_last_seen = hour_last_seen;
            return Ok(());
        }
        // the constructor, on (x, y)-(x + w, y + h), with an id of its own first
        let (mut x, mut y, mut x2, mut y2) = (x, y, x.wrapping_add(w), y.wrapping_add(h));
        if x > x2 {
            std::mem::swap(&mut x, &mut x2);
        }
        if y > y2 {
            std::mem::swap(&mut y, &mut y2);
        }
        let drawn = f64::from(rand.next(9_999_999)) + 100_000.0;
        let taken = zones
            .iter()
            .any(|zone| zone.in_all_zones && same(zone.id, drawn));
        zones.push(DesignationZone {
            id,
            x,
            y,
            z,
            h: y2.wrapping_sub(y).min(200),
            w: x2.wrapping_sub(x).min(200),
            zone_type,
            name,
            hour_last_seen,
            in_all_zones: !taken,
        });
        Ok(())
    }

    /// zombie.iso.areas.DesignationZone.save
    pub fn save(&self, output: &mut ByteBufferWriter) {
        output.put_double(self.id);
        output.put_int(self.x);
        output.put_int(self.y);
        output.put_int(self.z);
        output.put_int(self.h);
        output.put_int(self.w);
        write_string(output, Some(&self.zone_type));
        write_string(output, Some(&self.name));
        output.put_int(self.hour_last_seen);
    }
}
