//! zombie.characters.animals.AnimalZone: a zone of type "Animal" (`map_animals.bin`): a path or area animals use,
//! with the action they take there (`Follow`, `Eat`, `Sleep`...), the animal type, and the junctions where its
//! polyline meets another animal zone's.
use super::animal_zone_junction::AnimalZoneJunction;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_meta_grid::AnimalZoneRef;
use crate::zombie::iso::zones::zone::Zone;
use crate::zombie::iso::zones::zone_geometry_type::ZoneGeometryType;

/// zombie.characters.animals.AnimalZone (a `Zone` with the animal fields).
#[derive(Clone, Debug, PartialEq)]
pub struct AnimalZone {
    pub zone: Zone,
    pub animal_type: Option<String>,
    pub action: Option<String>,
    /// zombie.characters.animals.AnimalZone.junctions: null until the first junction is added.
    pub junctions: Option<Vec<AnimalZoneJunction>>,
    pub spawned_animals: bool,
    pub spawn_animal: bool,
}

impl Default for AnimalZone {
    /// zombie.characters.animals.AnimalZone(): `spawnAnimal` starts true.
    fn default() -> Self {
        AnimalZone {
            zone: Zone::default(),
            animal_type: None,
            action: None,
            junctions: None,
            spawned_animals: false,
            spawn_animal: true,
        }
    }
}

/// org.joml.Vector2f.length(float, float)
fn vector2f_length(x: f32, y: f32) -> f32 {
    f64::from(x * x + y * y).sqrt() as f32
}

impl AnimalZone {
    /// zombie.characters.animals.AnimalZone.load(ByteBuffer, int, Map, SharedStrings): `Zone.load`, then the action
    /// and animal type (`GameWindow.ReadString`, never null after a load) and the two flags.
    pub fn load(
        b: &mut ByteBuffer,
        world_version: i32,
        string_map: &[String],
    ) -> Result<Self, String> {
        let zone = Zone::load(b, world_version, string_map)?;
        let action = Some(read_string(b)?);
        let animal_type = Some(read_string(b)?);
        let spawn_animal = b.get()? != 0;
        let spawned_animals = b.get()? != 0;
        Ok(AnimalZone {
            zone,
            animal_type,
            action,
            junctions: None,
            spawned_animals,
            spawn_animal,
        })
    }

    /// zombie.characters.animals.AnimalZone.getDistanceOfPointFromStart: the polyline's length up to point `index`,
    /// through square centres, in float. `Err` where the original reads past the points
    /// (`ArrayIndexOutOfBoundsException` from `TIntArrayList.get`).
    pub fn get_distance_of_point_from_start(&self, point_index: i32) -> Result<f32, String> {
        let p = &self.zone.points;
        let n = p.len();
        let get = |i: usize| {
            p.get(i)
                .copied()
                .ok_or_else(|| format!("java.lang.ArrayIndexOutOfBoundsException: Index {i} out of bounds for length {n}"))
        };
        let mut length = 0.0f32;
        let mut i = 0i64;
        while i < i64::from(point_index) * 2 {
            let iu = i as usize;
            let x1 = get(iu)? as f32 + 0.5;
            let y1 = get(iu + 1)? as f32 + 0.5;
            let x2 = get((iu + 2) % n.max(1))? as f32 + 0.5;
            let y2 = get((iu + 3) % n.max(1))? as f32 + 0.5;
            length += vector2f_length(x2 - x1, y2 - y1);
            i += 2;
        }
        Ok(length)
    }

    /// zombie.characters.animals.AnimalZone.Dispose
    pub fn dispose(&mut self) {
        self.zone.dispose();
        self.animal_type = None;
        self.action = None;
        self.junctions = None;
        self.spawned_animals = false;
        self.spawn_animal = true;
    }

    /// zombie.characters.animals.AnimalZone.addJunction(AnimalZoneJunction): `ArrayList.contains` compares by
    /// identity, so a junction just loaded is always new.
    pub fn add_junction(&mut self, junction: AnimalZoneJunction) {
        self.junctions.get_or_insert_with(Vec::new).push(junction);
    }

    /// zombie.characters.animals.AnimalZone(String, String, int, int, int, int, int, String, String, boolean) of a
    /// polyline: its random id is `random_uuid`'s.
    #[allow(clippy::too_many_arguments)]
    pub fn new_polyline(
        [x, y, z]: [i32; 3],
        [w, h]: [i32; 2],
        points: Vec<i32>,
        polyline_width: i32,
        action: &str,
        animal_type: Option<&str>,
        spawn_animal: bool,
    ) -> Self {
        let mut zone = Zone::new("", "Animal", x, y, z, w, h);
        zone.id = Some(crate::zombie::iso::map_zone::random_uuid());
        zone.geometry_type = ZoneGeometryType::Polyline;
        zone.points = points;
        zone.polyline_width = polyline_width;
        AnimalZone {
            zone,
            animal_type: animal_type.map(String::from),
            action: Some(action.to_string()),
            junctions: None,
            spawned_animals: false,
            spawn_animal,
        }
    }

    /// zombie.characters.animals.AnimalZone.save(ByteBuffer, Map)
    pub fn save(&self, output: &mut ByteBufferWriter, index: &dyn Fn(&Option<String>) -> i16) {
        self.zone.save(output, index);
        write_string(output, self.action.as_deref());
        write_string(output, self.animal_type.as_deref());
        output.put(i8::from(self.spawn_animal));
        output.put(i8::from(self.spawned_animals));
    }

    /// zombie.characters.animals.AnimalZone.getIndexOfPoint
    pub fn get_index_of_point(&self, x: i32, y: i32) -> i32 {
        for (i, p) in self.zone.points.chunks(2).enumerate() {
            if p == [x, y] {
                return i as i32;
            }
        }
        -1
    }

    /// zombie.characters.animals.AnimalZone.hasJunction
    fn has_junction(&self, point_self: i32, other: AnimalZoneRef, point_other: i32) -> bool {
        self.junctions.iter().flatten().any(|j| {
            j.point_index_self == point_self
                && j.zone_other == Some(other)
                && j.point_index_other == point_other
        })
    }

    /// zombie.characters.animals.AnimalZone.getJunctionsBetween: `Err` for a zone that never had a junction (null)
    pub fn get_junctions_between(
        &self,
        t1: f32,
        t2: f32,
    ) -> Result<Vec<AnimalZoneJunction>, String> {
        let length = self.get_polyline_length();
        let all = self.junctions.as_ref();
        let all = all.ok_or("java.lang.NullPointerException: AnimalZone.junctions")?;
        let between = |j: &&AnimalZoneJunction| {
            j.distance_from_start / length >= t1 && j.distance_from_start / length <= t2
        };
        Ok(all.iter().filter(between).copied().collect())
    }

    /// zombie.iso.zones.Zone.getPolylineLength
    pub fn get_polyline_length(&self) -> f32 {
        let p = &self.zone.points;
        if !self.zone.is_polyline() || p.is_empty() {
            return 0.0;
        }
        let mut length = 0.0f32;
        for i in (0..p.len().saturating_sub(2)).step_by(2) {
            let (dx, dy) = (p[i + 2].wrapping_sub(p[i]), p[i + 3].wrapping_sub(p[i + 1]));
            length += vector2f_length(dx as f32, dy as f32);
        }
        length
    }

    /// The centres of the ends of the segment that starts at `points[i]`
    fn segment(&self, i: usize) -> [f32; 4] {
        let p = &self.zone.points;
        let at = |k: usize| p[(i + k) % p.len()] as f32 + 0.5;
        [at(0), at(1), at(2), at(3)]
    }

    /// The starts of the open polyline's segments, as the original's loops take them
    fn segment_starts(&self) -> impl Iterator<Item = usize> {
        (0..self.zone.points.len().saturating_sub(2)).step_by(2)
    }

    /// zombie.characters.animals.AnimalZone.getClosedPolylineLength
    pub fn get_closed_polyline_length(&self) -> f32 {
        if !self.zone.is_polyline() || self.zone.points.len() < 6 {
            return 0.0;
        }
        let mut length = 0.0f32;
        for i in (0..self.zone.points.len()).step_by(2) {
            let [x1, y1, x2, y2] = self.segment(i);
            length += vector2f_length(x2 - x1, y2 - y1);
        }
        length
    }

    /// zombie.characters.animals.AnimalZone.getPolylineSegment: -1 without one
    pub fn get_polyline_segment(&self, t: f32) -> i32 {
        let t = pz_math::clamp(t, 0.0, 1.0);
        let length = self.get_polyline_length();
        if length <= 0.0 {
            return -1;
        }
        let distance_from_start = length * t;
        let mut segment_start = 0.0f32;
        for i in self.segment_starts() {
            let [x1, y1, x2, y2] = self.segment(i);
            let segment_length = vector2f_length(x2 - x1, y2 - y1);
            if segment_start + segment_length >= distance_from_start {
                return i as i32;
            }
            segment_start += segment_length;
        }
        -1
    }

    /// zombie.characters.animals.AnimalZone.getPointOnPolyline: `out` is (0, 0) when there is none
    pub fn get_point_on_polyline(&self, t: f32, out: &mut [f32; 2]) -> bool {
        let t = pz_math::clamp(t, 0.0, 1.0);
        *out = [0.0, 0.0];
        let length = self.get_polyline_length();
        if length <= 0.0 {
            return false;
        }
        let distance_from_start = length * t;
        let mut segment_start = 0.0f32;
        for i in self.segment_starts() {
            let [x1, y1, x2, y2] = self.segment(i);
            let segment_length = vector2f_length(x2 - x1, y2 - y1);
            if segment_start + segment_length >= distance_from_start {
                let f = (distance_from_start - segment_start) / segment_length;
                *out = [x1 + (x2 - x1) * f, y1 + (y2 - y1) * f];
                return true;
            }
            segment_start += segment_length;
        }
        false
    }

    /// zombie.characters.animals.AnimalZone.getClosestPointOnPolyline: -1 for a shape that is no path; `out` stays
    /// when no segment is close (a single point gives NaN)
    pub fn get_closest_point_on_polyline(&self, px: f32, py: f32, out: &mut [f32; 2]) -> f32 {
        if !self.zone.is_polyline() && self.zone.points.len() < 6 {
            return -1.0;
        }
        let square = |v: f32| f64::from(v) * f64::from(v);
        let mut closest_dist = f32::MAX;
        let mut distance_from_start = 0.0f32;
        let mut length = 0.0f32;
        for i in self.segment_starts() {
            let [x1, y1, x2, y2] = self.segment(i);
            let segment_length = vector2f_length(x1 - x2, y1 - y2);
            let mut u = f64::from((px - x1) * (x2 - x1) + (py - y1) * (y2 - y1))
                / (square(x2 - x1) + square(y2 - y1));
            let mut xu = f64::from(x1) + u * f64::from(x2 - x1);
            let mut yu = f64::from(y1) + u * f64::from(y2 - y1);
            if u <= 0.0 {
                (xu, yu, u) = (f64::from(x1), f64::from(y1), 0.0);
            } else if u >= 1.0 {
                (xu, yu, u) = (f64::from(x2), f64::from(y2), 1.0);
            }
            // IsoUtils.DistanceToSquared
            let dist = (square(xu as f32 - px) + square(yu as f32 - py)) as f32;
            if dist < closest_dist {
                closest_dist = dist;
                *out = [xu as f32, yu as f32];
                distance_from_start = length + (u * f64::from(segment_length)) as f32;
            }
            length += segment_length;
        }
        distance_from_start / length
    }

    /// zombie.characters.animals.AnimalZone.getDirectionOnPolyline: `out` stays when there is no segment
    pub fn get_direction_on_polyline(&self, t: f32, out: &mut [f32; 2]) -> bool {
        let i = self.get_polyline_segment(t);
        if i == -1 {
            return false;
        }
        let [x1, y1, x2, y2] = self.segment(i as usize);
        let (x, y) = (x2 - x1, y2 - y1);
        // org.joml.Vector2f.normalize
        let inv_length = 1.0 / vector2f_length(x, y);
        *out = [x * inv_length, y * inv_length];
        true
    }
}

/// zombie.characters.animals.AnimalZone.addJunction(int, AnimalZone, int) of the zone `me`
fn add_junction_between(
    zones: &mut [AnimalZone],
    me: AnimalZoneRef,
    point_self: i32,
    other: AnimalZoneRef,
    point_other: i32,
) -> Result<(), String> {
    let other_points = zones[other.0 as usize].zone.points.len() as i32 / 2;
    let zone = &mut zones[me.0 as usize];
    let points = zone.zone.points.len() as i32 / 2;
    if zone.has_junction(point_self, other, point_other)
        || !(0..points).contains(&point_self)
        || other == me
        || !(0..other_points).contains(&point_other)
    {
        return Ok(());
    }
    let distance_from_start = zone.get_distance_of_point_from_start(point_self)?;
    zone.add_junction(AnimalZoneJunction {
        zone_self: me,
        point_index_self: point_self,
        zone_other: Some(other),
        point_index_other: point_other,
        distance_from_start,
    });
    Ok(())
}

/// zombie.characters.animals.AnimalZone.addJunctionsWithOtherZone
pub fn add_junctions_with_other_zone(
    zones: &mut [AnimalZone],
    me: AnimalZoneRef,
    other: AnimalZoneRef,
) -> Result<(), String> {
    for i in 0..zones[me.0 as usize].zone.points.len() / 2 {
        let p = &zones[me.0 as usize].zone.points;
        let index = zones[other.0 as usize].get_index_of_point(p[i * 2], p[i * 2 + 1]);
        if index != -1 {
            add_junction_between(zones, me, i as i32, other, index)?;
            add_junction_between(zones, other, index, me, i as i32)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A polyline through square centres (0,0) -> (3,4) -> (3,10): 5 squares to the second point, 5 + 6 to the third;
    /// a point index past the points is the original's out-of-bounds exception.
    #[test]
    fn distance_from_start_walks_the_polyline() {
        let mut z = AnimalZone::default();
        z.zone.points = vec![0, 0, 3, 4, 3, 10];
        assert_eq!(z.get_distance_of_point_from_start(0), Ok(0.0));
        assert_eq!(z.get_distance_of_point_from_start(1), Ok(5.0));
        assert_eq!(z.get_distance_of_point_from_start(2), Ok(11.0));
        assert!(z.get_distance_of_point_from_start(4).is_err());
    }

    /// Three quarters of 5 + 3 squares is on the second segment, whose direction is +y; the closest point to it is itself.
    #[test]
    fn points_and_directions_follow_the_polyline() {
        let points = vec![0, 0, 3, 4, 3, 7];
        let z = AnimalZone::new_polyline([0; 3], [4, 8], points, 0, "Follow", None, false);
        let mut p = [0.0; 2];
        assert!(z.get_point_on_polyline(0.75, &mut p));
        assert_eq!(p, [3.5, 5.5]);
        let mut d = [0.0; 2];
        assert!(z.get_direction_on_polyline(0.75, &mut d));
        assert_eq!(d, [0.0, 1.0]);
        let mut near = [0.0; 2];
        let t = z.get_closest_point_on_polyline(9.0, 5.5, &mut near);
        assert_eq!((t, near), (0.75, [3.5, 5.5]));
    }

    /// Two paths that share a square get one junction each, once.
    #[test]
    fn shared_squares_join_two_zones() -> Result<(), String> {
        let zone = |points| AnimalZone::new_polyline([0; 3], [9, 9], points, 0, "Eat", None, false);
        let mut zones = [zone(vec![0, 0, 3, 4]), zone(vec![3, 4, 8, 8])];
        for _ in 0..2 {
            add_junctions_with_other_zone(&mut zones, AnimalZoneRef(0), AnimalZoneRef(1))?;
        }
        let first = zones[0].junctions.clone().unwrap_or_default();
        assert_eq!((first.len(), first[0].point_index_self), (1, 1));
        assert_eq!(first[0].distance_from_start, 5.0);
        assert_eq!(zones[0].get_junctions_between(0.5, 1.0)?.len(), 1);
        assert!(zones[0].get_junctions_between(0.0, 0.5)?.is_empty());
        Ok(())
    }
}
