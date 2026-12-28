//! Offline v249 / v253 Zone.save / IsoMetaChunk.getZoneAt projection. Only the
//! native haveConstruction byte is writable; UUIDs, strings, geometry,
//! timestamps and spawned-zombie-zone records stay in their original order.
use std::collections::BTreeSet;
use zomboid_engine::{
    java_nio::{read_string, ByteBuffer},
    zombie::iso::{iso_meta_grid::IsoMetaGrid, zones::zone::Zone},
};

pub(super) struct ConstructionZones {
    bytes: Vec<u8>,
    zones: Vec<(usize, Zone)>,
    changed: BTreeSet<usize>,
}
impl ConstructionZones {
    pub(super) fn load(bytes: Vec<u8>) -> Result<Self, String> {
        fn count(b: &mut ByteBuffer, minimum: usize) -> Result<usize, String> {
            let n = b.get_int()?;
            if n < 0 || n as usize > b.remaining() / minimum {
                return Err("invalid map_zone record count".into());
            }
            Ok(n as usize)
        }
        let mut b = ByteBuffer::wrap(&bytes);
        let magic = b.get_bytes(4)? == b"ZONE";
        let version = b.get_int()?;
        // Zone.saveData is the same in both
        if !magic || !matches!(version, 249 | 253) {
            return Err("construction zones require native ZONE v249 or v253".into());
        }
        let strings = count(&mut b, 2)?;
        let mut table = Vec::with_capacity(strings);
        for _ in 0..strings {
            table.push(read_string(&mut b)?);
        }
        let n = count(&mut b, 49)?;
        let mut zones = Vec::with_capacity(n);
        for _ in 0..n {
            // Zone.saveData: x,y,z,w,h, geometry enum, optional points,
            // hourLastSeen, haveConstruction, lastActionTimestamp.
            let mut frame = b.clone();
            let valid_string = |i: i16| usize::try_from(i).is_ok_and(|i| i < table.len());
            if !valid_string(frame.get_short()?) || !valid_string(frame.get_short()?) {
                return Err("invalid native zone name/type".into());
            }
            frame.get_bytes(17)?;
            let geometry = frame.get()?;
            if !(0..=3).contains(&geometry) {
                return Err("unknown native zone geometry".into());
            }
            if geometry != 0 {
                if geometry == 2 {
                    frame.get()?;
                }
                let points = frame.get_short()?;
                if points < 0 || points % 2 != 0 {
                    return Err("malformed zone point list".into());
                }
                frame.get_bytes(points as usize * 4)?;
            }
            frame.get_int()?;
            let at = frame.position();
            if !matches!(frame.get()?, 0 | 1) {
                return Err("noncanonical zone construction flag".into());
            }
            frame.get_int()?;
            if !valid_string(frame.get_short()?) {
                return Err("invalid original zone name".into());
            }
            frame.get_bytes(16)?;
            let zone = Zone::load(&mut b, version, &table)?;
            if b.position() != frame.position() {
                return Err("invalid native zone framing".into());
            }
            zones.push((at, zone));
        }
        let spawned = count(&mut b, 6)?;
        for _ in 0..spawned {
            read_string(&mut b)?;
            let ids = count(&mut b, 16)?;
            b.get_bytes(ids * 16)?;
        }
        if b.remaining() != 0 {
            return Err("unrecognized native zone tail".into());
        }
        Ok(Self {
            bytes,
            zones,
            changed: BTreeSet::new(),
        })
    }

    // Original registerZone excludes WorldGen and suspicious zones; meta
    // cell registration requires an intersection with this 8x8 chunk.
    // getZoneAt scans that list backwards and returns the first preferred
    // match, otherwise the last registered matching zone.
    fn selected(
        &mut self,
        grid: &IsoMetaGrid,
        (x, y, z): (i32, i32, i32),
    ) -> Result<Option<usize>, String> {
        use zomboid_engine::zombie::core::math::pz_math;
        let (wx, wy) = (
            pz_math::fastfloor(x as f32 / 8.0),
            pz_math::fastfloor(y as f32 / 8.0),
        );
        let (cx, cy) = (
            pz_math::fastfloor(wx as f32 / 32.0),
            pz_math::fastfloor(wy as f32 / 32.0),
        );
        if cx < grid.min_x || cx > grid.max_x || cy < grid.min_y || cy > grid.max_y {
            return Ok(None);
        }
        let mut highest = None;
        for (at, zone) in self.zones.iter_mut().rev() {
            // Original files include unregistered INT_MAX sentinel polygons.
            // Preserve their bytes, but never perform overflowing spatial arithmetic.
            if zone.x.checked_add(zone.w).is_none()
                || zone.y.checked_add(zone.h).is_none()
                || zone
                    .type_
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("WorldGen"))
                || i64::from(zone.x) < i64::from(grid.min_x) * 256 - 100
                || i64::from(zone.y) < i64::from(grid.min_y) * 256 - 100
                || i64::from(zone.x) + i64::from(grid.grid_x())
                    > (i64::from(grid.max_x) + 1) * 256 + 100
                || i64::from(zone.y) + i64::from(grid.grid_y())
                    > (i64::from(grid.max_y) + 1) * 256 + 100
                || !(-32..=31).contains(&zone.z)
                || zone.w > 1202
                || zone.h > 1202
                || zone.z != z
                || x < zone.x
                || x >= zone.x + zone.w
                || y < zone.y
                || y >= zone.y + zone.h
            {
                continue;
            }
            // addZone registers cells with Java truncating integer division,
            // then IsoMetaCell.addZone limits the actual chunk range.
            if !(zone.x / 256..=(zone.x + zone.w) / 256).contains(&cx)
                || !(zone.y / 256..=(zone.y + zone.h) / 256).contains(&cy)
            {
                continue;
            }
            let xmax = (zone.x + zone.w) / 8 - i32::from((zone.x + zone.w) % 8 == 0);
            let ymax = (zone.y + zone.h) / 8 - i32::from((zone.y + zone.h) % 8 == 0);
            if !(zone.x / 8..=xmax).contains(&wx) || !(zone.y / 8..=ymax).contains(&wy) {
                continue;
            }
            if (zone.is_polygon() && zone.points.len() < 6)
                || (zone.is_polyline() && zone.polyline_width > 0 && zone.points.len() < 4)
            {
                return Err("unsupported construction zone geometry".into());
            }
            if zone.contains(x, y, z) && zone.intersects(wx * 8, wy * 8, z, 8, 8) {
                if zone.is_preferred_zone_for_square {
                    return Ok(Some(*at));
                }
                if highest.is_none() {
                    highest = Some(*at);
                }
            }
        }
        Ok(highest)
    }
    pub(super) fn mark(
        &mut self,
        grid: &IsoMetaGrid,
        square: (i32, i32, i32),
    ) -> Result<(), String> {
        if let Some(at) = self.selected(grid, square)? {
            self.merge_offsets(&[at])?;
        }
        Ok(())
    }
    pub(super) fn changed_offsets(&self) -> Vec<usize> {
        self.changed.iter().copied().collect()
    }
    pub(super) fn merge_offsets(&mut self, offsets: &[usize]) -> Result<(), String> {
        for &at in offsets {
            if self.zones.binary_search_by_key(&at, |(at, _)| *at).is_err() {
                return Err("unknown construction zone flag offset".into());
            }
        }
        for &at in offsets {
            if self.bytes[at] == 0 {
                self.bytes[at] = 1;
                self.changed.insert(at);
                let i = self
                    .zones
                    .binary_search_by_key(&at, |(at, _)| *at)
                    .map_err(|_| "unknown construction zone")?;
                self.zones[i].1.have_construction = true;
            }
        }
        Ok(())
    }
    pub(super) fn changed_bytes(&self) -> Option<&[u8]> {
        (!self.changed.is_empty()).then_some(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::java_nio::{write_string, ByteBufferWriter};
    #[test]
    fn native_flag_offsets_are_atomic_and_preserve_all_other_bytes() {
        [249, 253].into_iter().for_each(flag_offsets);
    }

    fn flag_offsets(version: i32) {
        let mut w = ByteBufferWriter::new();
        w.put_bytes(b"ZONE");
        w.put_int(version);
        w.put_int(2);
        write_string(&mut w, Some("Test"));
        write_string(&mut w, Some("TownZone"));
        w.put_int(2);
        let mut offsets = Vec::new();
        for i in 0..2 {
            w.put_short(0);
            w.put_short(1);
            w.put_int(100 + i);
            w.put_int(100);
            w.put(0);
            w.put_int(10);
            w.put_int(10);
            w.put(0);
            w.put_int(4);
            offsets.push(w.position());
            w.put(0);
            w.put_int(8);
            w.put_short(0);
            w.put_long(11);
            w.put_long(i as i64);
        }
        w.put_int(0);
        let bytes = w.bytes().to_vec();
        let mut zones = ConstructionZones::load(bytes.clone()).unwrap();
        assert!(zones.merge_offsets(&[offsets[1], 0]).is_err());
        assert!(zones.changed_bytes().is_none());
        zones.merge_offsets(&[offsets[1]]).unwrap();
        zones.merge_offsets(&[offsets[1]]).unwrap();
        let mut expected = bytes;
        expected[offsets[1]] = 1;
        assert_eq!(zones.changed_offsets(), vec![offsets[1]]);
        assert_eq!(zones.changed_bytes().unwrap(), expected);
        assert!(ConstructionZones::load(expected)
            .unwrap()
            .changed_bytes()
            .is_none());
    }
}
