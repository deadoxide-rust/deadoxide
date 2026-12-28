//! zombie.iso.areas.DesignationZoneAnimal: the pens the player draws, what stands in them, and the hours they were
//! out of sight. What a save holds of a zone is `iso::areas::designation_zone::DesignationZone`.
use std::collections::BTreeMap;

use super::ground::{Cx, ItemKey, Key, Square, ZoneObject};
use super::LiveAnimals;
use crate::zombie::iso::areas::designation_zone::DesignationZone;

/// `DesignationZone.id`
pub type ZoneId = f64;
/// `ZONE_TYPE`
pub const ZONE_TYPE: &str = "AnimalZone";
/// `MAX_ZONE_WIDTH_TILES`
const MAX_ZONE_WIDTH_TILES: i32 = 200;

/// The fields of DesignationZone and DesignationZoneAnimal. The `HashSet` of the animals goes by identity hash in the
/// original, so its order is free there; here it is the order they came in.
#[derive(Clone, Debug, PartialEq)]
pub struct DesignationZoneAnimal {
    pub id: ZoneId,
    pub hour_last_seen: i32,
    pub last_action_timestamp: i32,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub w: i32,
    pub h: i32,
    pub streamed: bool,
    pub animals: Vec<Key>,
    /// The bodies of animals, by the host's number
    pub corpses: Vec<i32>,
    pub troughs: Vec<Square>,
    pub hutchs: Vec<Square>,
    pub food_on_ground: Vec<ItemKey>,
    pub near_water_squares: Vec<Square>,
    pub nb_of_dung: i32,
    pub nb_of_feather: i32,
    pub roof_areas: Vec<Square>,
}

impl DesignationZoneAnimal {
    /// zombie.iso.areas.DesignationZone(type, name, x, y, z, x2, y2, doSync) with its id drawn
    fn new(id: ZoneId, name: &str, (x, y): (i32, i32), z: i32, (x2, y2): (i32, i32)) -> Self {
        let (x, x2) = if x > x2 { (x2, x) } else { (x, x2) };
        let (y, y2) = if y > y2 { (y2, y) } else { (y, y2) };
        DesignationZoneAnimal {
            id,
            hour_last_seen: 0,
            last_action_timestamp: 0,
            name: name.to_string(),
            x,
            y,
            z,
            w: (x2 - x).min(MAX_ZONE_WIDTH_TILES),
            h: (y2 - y).min(MAX_ZONE_WIDTH_TILES),
            streamed: true,
            animals: Vec::new(),
            corpses: Vec::new(),
            troughs: Vec::new(),
            hutchs: Vec::new(),
            food_on_ground: Vec::new(),
            near_water_squares: Vec::new(),
            nb_of_dung: 0,
            nb_of_feather: 0,
            roof_areas: Vec::new(),
        }
    }

    /// The zone of a save (`DesignationZone.load`)
    pub fn from_saved(saved: &DesignationZone) -> Self {
        let mut zone = Self::new(
            saved.id,
            &saved.name,
            (saved.x, saved.y),
            saved.z,
            (saved.x + saved.w, saved.y + saved.h),
        );
        zone.hour_last_seen = saved.hour_last_seen;
        zone
    }

    /// The corners `isFullyStreamed` and `isStillStreamed` look at
    pub fn corners(&self) -> [Square; 2] {
        [
            (self.x, self.y, self.z),
            (self.x + self.w - 1, self.y + self.h - 1, self.z),
        ]
    }

    /// zombie.iso.areas.DesignationZone.isFullyStreamed
    pub fn is_fully_streamed(&self, cx: &Cx) -> bool {
        self.corners().iter().all(|sq| cx.ground.loaded(*sq))
    }

    /// The test of zombie.iso.areas.DesignationZoneAnimal.getZone
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

impl LiveAnimals {
    /// zombie.iso.areas.DesignationZoneAnimal.getZoneById
    pub fn zone(&self, id: ZoneId) -> Option<&DesignationZoneAnimal> {
        self.zones.iter().find(|z| z.id == id)
    }
    pub fn zone_mut(&mut self, id: ZoneId) -> Option<&mut DesignationZoneAnimal> {
        self.zones.iter_mut().find(|z| z.id == id)
    }

    /// zombie.iso.areas.DesignationZoneAnimal.getZone(x, y, z)
    pub fn zone_at(&self, (x, y, z): Square) -> Option<ZoneId> {
        let found = self.zones.iter().find(|d| d.contains(x, y) && d.z == z);
        found.map(|d| d.id)
    }

    /// `new DesignationZoneAnimal(name, x, y, z, x2, y2, doSync)`
    pub fn add_zone(
        &mut self,
        name: &str,
        from: (i32, i32),
        z: i32,
        to: (i32, i32),
        cx: &mut Cx,
    ) -> Result<ZoneId, String> {
        let id = f64::from(cx.rand.next(9_999_999)) + 100_000.0;
        self.zones
            .push(DesignationZoneAnimal::new(id, name, from, z, to));
        self.check_zone_contents(id, cx)?;
        Ok(id)
    }

    /// zombie.iso.areas.DesignationZoneAnimal.removeZone: with all the zones it touches
    pub fn remove_zone(&mut self, id: ZoneId) {
        let connected = self.all_d_zones(Vec::new(), id, None);
        self.zones.retain(|z| !connected.contains(&z.id));
    }

    /// zombie.iso.areas.DesignationZoneAnimal.getAllDZones
    pub fn all_d_zones(
        &self,
        mut result: Vec<ZoneId>,
        id: ZoneId,
        previous: Option<ZoneId>,
    ) -> Vec<ZoneId> {
        let Some(zone) = self.zone(id) else {
            return result;
        };
        if !result.contains(&id) {
            result.push(id);
        }
        let along_x =
            (zone.x..zone.x + zone.w).flat_map(|x| [(x, zone.y - 1), (x, zone.y + zone.h)]);
        let along_y =
            (zone.y..zone.y + zone.h).flat_map(|y| [(zone.x - 1, y), (zone.x + zone.w, y)]);
        let mut connected = Vec::new();
        for (x, y) in along_x.chain(along_y) {
            if let Some(next) = self.zone_at((x, y, zone.z)) {
                if !result.contains(&next) && Some(next) != previous {
                    result.push(next);
                    connected.push(next);
                }
            }
        }
        for next in connected {
            if next != id {
                result = self.all_d_zones(result, next, Some(id));
            }
        }
        result
    }

    /// The connected zones of `getAllDZones(null, zone, null)`
    fn connected(&self, id: ZoneId) -> impl Iterator<Item = &DesignationZoneAnimal> {
        let ids = self.all_d_zones(Vec::new(), id, None);
        ids.into_iter().filter_map(|z| self.zone(z))
    }

    /// zombie.iso.areas.DesignationZoneAnimal.getAnimalsInZone
    pub fn animals_in_zone(&self, id: ZoneId) -> Vec<Key> {
        let animals = self.zone(id).map(|z| z.animals.clone());
        let mut animals = animals.unwrap_or_default();
        animals.retain(|k| self.get(*k).is_some());
        animals
    }

    /// zombie.iso.areas.DesignationZoneAnimal.getAnimalsConnected
    pub fn animals_connected(&self, id: ZoneId) -> Vec<Key> {
        let mut result = Vec::new();
        for zone in self.connected(id) {
            for k in &zone.animals {
                if self.get(*k).is_some_and(|a| !a.animal.on_hook) && !result.contains(k) {
                    result.push(*k);
                }
            }
        }
        result
    }

    /// zombie.iso.areas.DesignationZoneAnimal.getTroughsConnected
    pub fn troughs_connected(&self, id: ZoneId) -> Vec<Square> {
        self.connected(id).flat_map(|z| z.troughs.clone()).collect()
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getHutchsConnected
    pub fn hutchs_connected(&self, id: ZoneId) -> Vec<Square> {
        self.connected(id).flat_map(|z| z.hutchs.clone()).collect()
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getFoodOnGroundConnected
    pub fn food_on_ground_connected(&self, id: ZoneId) -> Vec<ItemKey> {
        (self.connected(id))
            .flat_map(|z| z.food_on_ground.clone())
            .collect()
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getNearWaterSquaresConnected
    pub fn near_water_squares_connected(&self, id: ZoneId) -> Vec<Square> {
        (self.connected(id))
            .flat_map(|z| z.near_water_squares.clone())
            .collect()
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getRoofAreasConnected
    pub fn roof_areas_connected(&self, id: ZoneId) -> Vec<Square> {
        (self.connected(id))
            .flat_map(|z| z.roof_areas.clone())
            .collect()
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getCorpsesConnected
    pub fn corpses_connected(&self, id: ZoneId) -> Vec<i32> {
        let mut result = Vec::new();
        for corpse in self.connected(id).flat_map(|z| z.corpses.iter()) {
            if !result.contains(corpse) {
                result.push(*corpse);
            }
        }
        result
    }
    /// zombie.iso.areas.DesignationZoneAnimal.getFullZoneSize
    pub fn full_zone_size(&self, id: ZoneId) -> i32 {
        self.connected(id).map(|z| z.w * z.h).sum()
    }

    /// zombie.iso.areas.DesignationZoneAnimal.addItemOnGround
    pub fn add_item_on_ground(&mut self, object: ZoneObject, sq: Square) {
        let id = self.zone_at(sq);
        if let Some(zone) = id.and_then(|z| self.zone_mut(z)) {
            Self::count_item(zone, object);
        }
    }

    fn count_item(zone: &mut DesignationZoneAnimal, object: ZoneObject) {
        if let ZoneObject::Item {
            item,
            food,
            dung,
            feather,
        } = object
        {
            if food && !zone.food_on_ground.contains(&item) {
                zone.food_on_ground.push(item);
            }
            zone.nb_of_dung += i32::from(dung);
            zone.nb_of_feather += i32::from(feather);
        }
    }

    /// zombie.iso.areas.DesignationZoneAnimal.removeItemFromGround
    pub fn remove_item_from_ground(&mut self, item: ItemKey, sq: Square) {
        let id = self.zone_at(sq);
        if let Some(zone) = id.and_then(|z| self.zone_mut(z)) {
            if let Some(i) = zone.food_on_ground.iter().position(|f| *f == item) {
                zone.food_on_ground.remove(i);
            }
        }
    }

    /// zombie.iso.areas.DesignationZoneAnimal.addNewRoof
    pub fn add_new_roof(&mut self, (x, y, z): Square) {
        let zone = self.zones.iter_mut().find(|d| d.contains(x, y));
        if let Some(zone) = zone.filter(|d| z > d.z) {
            zone.roof_areas.push((x, y, z));
        }
    }

    /// zombie.iso.areas.DesignationZoneAnimal.check, with reAttachAnimal
    pub fn check_zone_contents(&mut self, id: ZoneId, cx: &mut Cx) -> Result<(), String> {
        let Some(zone) = self.zone(id).filter(|z| z.is_fully_streamed(cx)) else {
            return Ok(());
        };
        let (x0, y0, z, w, h) = (zone.x, zone.y, zone.z, zone.w, zone.h);
        for animal in self.animals_in_zone(id) {
            self.set_d_zone(animal, None);
        }
        if let Some(zone) = self.zone_mut(id) {
            zone.near_water_squares.clear();
            zone.animals.clear();
            zone.corpses.clear();
            zone.hutchs.clear();
            zone.food_on_ground.clear();
            zone.nb_of_dung = 0;
            zone.nb_of_feather = 0;
            zone.roof_areas.clear();
        }
        let connected = self.all_d_zones(Vec::new(), id, None);
        let mut on_square: BTreeMap<Square, Vec<Key>> = BTreeMap::new();
        for (k, a) in self.iter() {
            if let Some(sq) = a.current {
                on_square.entry(sq).or_default().push(k);
            }
        }
        for x in x0..x0 + w {
            for y in y0..y0 + h {
                let sq = (x, y, z);
                let Some(found) = cx.ground.zone_square(sq) else {
                    continue;
                };
                for animal in on_square.get(&sq).into_iter().flatten() {
                    self.set_d_zone(*animal, Some(id));
                    self.m(*animal).connected_d_zone = connected.clone();
                }
                let mut near_water = Vec::new();
                for object in &found.objects {
                    if *object == ZoneObject::Water {
                        for x2 in x - 1..x + 2 {
                            for y2 in y - 1..y + 2 {
                                let sq2 = (x2, y2, z);
                                if cx.ground.is_free(sq2, false) && self.zone_at(sq2) == Some(id) {
                                    near_water.push(sq2);
                                }
                            }
                        }
                    }
                }
                let Some(zone) = self.zone_mut(id) else {
                    return Ok(());
                };
                if found.have_roof {
                    zone.roof_areas.push(sq);
                }
                for object in &found.objects {
                    match object {
                        ZoneObject::Item { .. } => Self::count_item(zone, *object),
                        ZoneObject::Trough if !zone.troughs.contains(&sq) => zone.troughs.push(sq),
                        ZoneObject::Hutch if !zone.hutchs.contains(&sq) => zone.hutchs.push(sq),
                        _ => {}
                    }
                }
                for sq2 in near_water {
                    if !zone.near_water_squares.contains(&sq2) {
                        zone.near_water_squares.push(sq2);
                    }
                }
                zone.corpses.extend(found.corpses);
            }
        }
        // reAttachAnimal (`IsoFeedingTrough.linkedAnimals` is only shown by a debug panel)
        let animals = self.animals_in_zone(id);
        let hutchs = self.zone(id).map(|z| z.hutchs.clone());
        for hutch in hutchs.unwrap_or_default() {
            if let Some(hutch) = self.hutches.get_mut(&hutch) {
                hutch.animal_outside = animals.clone();
            }
        }
        Ok(())
    }

    /// zombie.iso.areas.DesignationZoneAnimal.doMeta
    pub fn zone_do_meta(&mut self, id: ZoneId, hours: i32, cx: &mut Cx) -> Result<(), String> {
        self.check_zone_contents(id, cx)?;
        let animals = self.animals_in_zone(id);
        for babies in [false, true] {
            for k in &animals {
                if self.a(*k).animal.is_baby() == babies {
                    self.update_stats_away(*k, hours, cx)?;
                }
            }
        }
        let hutchs = self.zone(id).map(|z| z.hutchs.clone());
        for hutch in hutchs.unwrap_or_default() {
            self.hutch_do_meta(hutch, hours, cx);
        }
        for k in animals {
            self.force_wander_now(k);
        }
        Ok(())
    }

    /// zombie.iso.areas.DesignationZone.update: every 2.5 s, checkStreamed and check
    pub fn update_zones(&mut self, cx: &mut Cx) -> Result<(), String> {
        if cx.tick.wall_millis <= self.zones_last_update + 2500 {
            return Ok(());
        }
        self.zones_last_update = cx.tick.wall_millis;
        let ids: Vec<ZoneId> = self.zones.iter().map(|z| z.id).collect();
        for id in ids {
            self.check_streamed(id, cx)?;
            self.check_zone_contents(id, cx)?;
        }
        Ok(())
    }

    /// zombie.iso.areas.DesignationZone.checkStreamed
    fn check_streamed(&mut self, id: ZoneId, cx: &mut Cx) -> Result<(), String> {
        let now = cx.tick.world_age_hours as i32;
        let Some(zone) = self.zone_mut(id) else {
            return Ok(());
        };
        let full = zone.is_fully_streamed(cx);
        if full && !zone.streamed {
            zone.streamed = true;
            let hours = now - zone.hour_last_seen;
            self.zone_do_meta(id, hours, cx)?;
        } else if !full && zone.streamed {
            zone.streamed = false;
            zone.hour_last_seen = now;
        }
        Ok(())
    }

    /// zombie.iso.areas.DesignationZone.unloading, when a chunk leaves
    pub fn zones_unloading(&mut self, cx: &Cx) {
        for zone in &mut self.zones {
            let still = zone.corners().iter().any(|sq| cx.ground.loaded(*sq));
            if !still && zone.streamed {
                zone.streamed = false;
                zone.hour_last_seen = cx.tick.world_age_hours as i32;
            }
        }
    }

    /// The zones as a save holds them (`DesignationZone.save`)
    pub fn saved_zones(&self) -> Vec<DesignationZone> {
        self.zones
            .iter()
            .map(|z| DesignationZone {
                id: z.id,
                x: z.x,
                y: z.y,
                z: z.z,
                h: z.h,
                w: z.w,
                zone_type: ZONE_TYPE.to_string(),
                name: z.name.clone(),
                hour_last_seen: z.hour_last_seen,
                in_all_zones: true,
            })
            .collect()
    }
}
