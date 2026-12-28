use std::num::NonZeroU16;

use super::building_def::BuildingDef;
use super::iso_meta_grid::{BuildingRef, RoomRef, ZoneRef};
use super::room_def::RoomDef;

/// zombie.iso.IsoMetaChunk: per-chunk meta data: zombie intensity and the rooms and zones overlapping the chunk.
/// A map has about four million of them, nearly all without rooms and zones, so the lists are allocated on first use
/// (null `rooms` / `zones` in the original) and an `Option<IsoMetaChunk>` stays 16 bytes. About 900 000 have one zone
/// and nothing else: that one is kept in place, without a list.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoMetaChunk {
    /// zombieIntensity + 1
    intensity_plus_one: NonZeroU16,
    /// `only_zone` is the chunk's one zone, and there is no list
    one: bool,
    /// 0 unless `one`
    only_zone: ZoneRef,
    /// None when both lists are empty, or `one`
    lists: Option<Box<Lists>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Lists {
    rooms: Vec<RoomRef>,
    zones: Vec<ZoneRef>,
}

impl Default for IsoMetaChunk {
    fn default() -> Self {
        IsoMetaChunk {
            intensity_plus_one: NonZeroU16::MIN,
            one: false,
            only_zone: ZoneRef(0),
            lists: None,
        }
    }
}

impl IsoMetaChunk {
    /// zombie.iso.IsoMetaChunk.getZonesSize
    pub fn get_zones_size(&self) -> usize {
        self.zones().len()
    }
    pub fn zones(&self) -> &[ZoneRef] {
        if self.one {
            return std::slice::from_ref(&self.only_zone);
        }
        self.lists.as_ref().map_or(&[], |l| &l.zones)
    }
    /// zombie.iso.IsoMetaChunk.addZone
    pub fn add_zone(&mut self, zone: ZoneRef) {
        if self.one || self.lists.is_some() {
            self.lists().zones.push(zone);
        } else {
            (self.one, self.only_zone) = (true, zone);
        }
    }
    /// The lists, with the zone kept in place moved to them
    fn lists(&mut self) -> &mut Lists {
        let lists = self.lists.get_or_insert_default();
        if std::mem::take(&mut self.one) {
            lists.zones.push(self.only_zone);
            self.only_zone = ZoneRef(0);
        }
        lists
    }
    /// zombie.iso.IsoMetaChunk.removeZone: the first occurrence.
    pub fn remove_zone(&mut self, zone: ZoneRef) {
        if self.one && self.only_zone == zone {
            return self.clear_zones();
        }
        if let Some(l) = &mut self.lists {
            if let Some(i) = l.zones.iter().position(|z| *z == zone) {
                l.zones.remove(i);
            }
        }
        self.drop_empty_lists();
    }
    /// zombie.iso.IsoMetaChunk.clearZones
    pub fn clear_zones(&mut self) {
        (self.one, self.only_zone) = (false, ZoneRef(0));
        if let Some(l) = &mut self.lists {
            l.zones.clear();
        }
        self.drop_empty_lists();
    }
    /// The zones' new positions in the grid's list after others left it (`new_index` by old position).
    pub fn renumber_zones(&mut self, new_index: &[ZoneRef]) {
        if self.one {
            self.only_zone = new_index[self.only_zone.0 as usize];
        }
        if let Some(l) = &mut self.lists {
            for z in &mut l.zones {
                *z = new_index[z.0 as usize];
            }
        }
    }
    fn drop_empty_lists(&mut self) {
        if self
            .lists
            .as_ref()
            .is_some_and(|l| l.rooms.is_empty() && l.zones.is_empty())
        {
            self.lists = None;
        }
        let one = self.lists.as_ref().and_then(|l| match l.zones[..] {
            [zone] if l.rooms.is_empty() => Some(zone),
            _ => None,
        });
        if let Some(zone) = one {
            (self.one, self.only_zone, self.lists) = (true, zone, None);
        }
    }
    /// zombie.iso.IsoMetaChunk.getRoomsSize
    pub fn get_rooms_size(&self) -> usize {
        self.rooms().len()
    }
    pub fn rooms(&self) -> &[RoomRef] {
        self.lists.as_ref().map_or(&[], |l| &l.rooms)
    }
    /// zombie.iso.IsoMetaChunk.setZombieIntensity
    pub fn set_zombie_intensity(&mut self, v: u8) {
        self.intensity_plus_one = NonZeroU16::MIN.saturating_add(u16::from(v));
    }
    /// zombie.iso.IsoMetaChunk.getUnadjustedZombieIntensity
    pub fn get_unadjusted_zombie_intensity(&self) -> i32 {
        i32::from(self.intensity_plus_one.get()) - 1
    }
    /// zombie.iso.IsoMetaChunk.addRoom
    pub fn add_room(&mut self, room: RoomRef) {
        self.lists().rooms.push(room);
    }
    /// zombie.iso.IsoMetaChunk.removeRoom
    pub fn remove_room(&mut self, room: RoomRef) {
        if let Some(l) = &mut self.lists {
            if let Some(i) = l.rooms.iter().position(|r| *r == room) {
                l.rooms.remove(i);
            }
        }
        self.drop_empty_lists();
    }
    /// zombie.iso.IsoMetaChunk.getRoomAt: the room added last wins, a user-defined one before any other.
    pub fn get_room_at(&self, defs: &[RoomDef], x: i32, y: i32, z: i32) -> Option<RoomRef> {
        let mut non_user_defined = None;
        for &r in self.rooms().iter().rev() {
            let room = &defs[r.0 as usize];
            if !room.is_empty_outside() && room.level == z && room.contains(x, y) {
                if room.user_defined {
                    return Some(r);
                }
                if non_user_defined.is_none() {
                    non_user_defined = Some(r);
                }
            }
        }
        non_user_defined
    }
    /// zombie.iso.IsoMetaChunk.getEmptyOutsideAt
    pub fn get_empty_outside_at(
        &self,
        defs: &[RoomDef],
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<RoomRef> {
        self.rooms().iter().copied().find(|r| {
            let room = &defs[r.0 as usize];
            room.is_empty_outside() && room.level == z && room.contains(x, y)
        })
    }
}

impl IsoMetaChunk {
    /// zombie.iso.IsoMetaChunk.getAssociatedBuildingAt: the building of the first room (in the order they were added)
    /// whose rect, widened by one square on the north and west sides, holds the tile; only buildings that reach the
    /// ground level count.
    pub fn get_associated_building_at(
        &self,
        defs: &[RoomDef],
        buildings: &[BuildingDef],
        x: i32,
        y: i32,
    ) -> Option<BuildingRef> {
        for &r in self.rooms() {
            let room = &defs[r.0 as usize];
            let b = room.building?;
            if buildings[b.0 as usize].get_max_level(defs) >= 0 {
                for rr in &room.rects {
                    if rr.x - 1 <= x && rr.y - 1 <= y && x <= rr.get_x2() && y <= rr.get_y2() {
                        return room.building;
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_intensity_is_kept_and_removed_lists_leave_the_empty_chunk() {
        assert_eq!(std::mem::size_of::<Option<IsoMetaChunk>>(), 16);
        let mut c = IsoMetaChunk::default();
        assert_eq!(c.get_unadjusted_zombie_intensity(), 0);
        for v in 0..=255u8 {
            c.set_zombie_intensity(v);
            assert_eq!(c.get_unadjusted_zombie_intensity(), i32::from(v));
        }
        let empty = c.clone();
        c.add_room(RoomRef(1));
        c.add_room(RoomRef(2));
        c.add_zone(ZoneRef(3));
        c.remove_room(RoomRef(1));
        assert_eq!(
            (c.rooms(), c.zones()),
            (&[RoomRef(2)][..], &[ZoneRef(3)][..])
        );
        c.clear_zones();
        assert_eq!((c.get_rooms_size(), c.get_zones_size()), (1, 0));
        c.remove_room(RoomRef(2));
        assert_eq!(c, empty);
        // one zone alone has no list, whichever way it came to be alone
        c.add_zone(ZoneRef(0));
        let one = c.clone();
        assert_eq!((c.zones(), c.lists.is_none()), (&[ZoneRef(0)][..], true));
        c.add_zone(ZoneRef(2));
        c.add_room(RoomRef(1));
        c.renumber_zones(&[ZoneRef(5), ZoneRef(6), ZoneRef(7)]);
        assert_eq!(c.zones(), [ZoneRef(5), ZoneRef(7)]);
        c.remove_zone(ZoneRef(7));
        c.remove_room(RoomRef(1));
        assert_eq!((c.zones(), c.lists.is_none()), (&[ZoneRef(5)][..], true));
        c.renumber_zones(&[ZoneRef(0); 6]);
        assert_eq!(c, one);
        c.remove_zone(ZoneRef(1));
        assert_eq!(c, one);
        c.remove_zone(ZoneRef(0));
        assert_eq!(c, empty);
    }
}
