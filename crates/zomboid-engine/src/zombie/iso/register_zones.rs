//! zombie.iso.IsoMetaGrid's zone registration from Lua (the `OnLoadMapZones` handlers): the overloads that make the
//! zone from its fields, the vehicle, mannequin, animal and world generation zones, the room tones, and the removal of
//! the zones a map folder of higher priority covers.
use super::iso_meta_cell::IsoMetaCell;
use super::iso_meta_grid::{
    IsoMetaGrid, MannequinZoneRef, VehicleZoneRef, WorldGenZoneRef, ZoneRef,
};
use super::objects::iso_mannequin::{string_property, MannequinZone};
use super::worldgen::zones::world_gen_zone::WorldGenZone;
use super::zones::room_tone::RoomTone;
use super::zones::vehicle_zone::VehicleZone;
use super::zones::zone::Zone;
use super::zones::zone_geometry_type::ZoneGeometryType;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, R};
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::core::math::pz_math;
use crate::zombie::vehicles::clipper::Clipper;
use crate::zombie::vehicles::clipper_offset;

/// The class of the zone a registration returned to its caller (which only tests it for null).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneClass {
    Zone,
    AnimalZone,
    MannequinZone,
    VehicleZone,
    WorldGenZone,
}

fn npe() -> Throwable {
    Throwable::Java {
        class: "java.lang.NullPointerException",
        message: None,
    }
}

/// zombie.iso.zones.Zone(String, String, int, int, int, int, int), null names included.
fn new_zone(name: Option<&str>, type_: Option<&str>, r: [i32; 5]) -> Zone {
    let mut zone = Zone::new("", "", r[0], r[1], r[2], r[3], r[4]);
    zone.name = name.map(str::to_string);
    zone.type_ = type_.map(str::to_string);
    zone.original_name.clone_from(&zone.name);
    zone
}

impl IsoMetaGrid {
    /// zombie.iso.IsoMetaGrid.registerZone(String, String, int, int, int, int, int): a rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn register_new_zone(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        x: i32,
        y: i32,
        z: i32,
        width: i32,
        height: i32,
        log: &mut Vec<String>,
    ) {
        self.register_zone_of(new_zone(name, type_, [x, y, z, width, height]), log);
    }

    /// zombie.iso.IsoMetaGrid.registerZone(String, String, int, int, int, int, int, ZoneGeometryType, TIntArrayList,
    /// int), the new zone made by the caller. Unlike registerZone(Zone), the bounds take the zone's own size. A zone
    /// that looks broken is logged and left out (the caller still gets it).
    fn register_zone_of(&mut self, mut zone: Zone, log: &mut Vec<String>) {
        zone.is_preferred_zone_for_square =
            Zone::is_preferred_zone_for_square(zone.type_.as_deref());
        if zone.x >= self.min_x * 256 - 100
            && zone.y >= self.min_y * 256 - 100
            && zone.x.wrapping_add(zone.w) <= (self.max_x + 1) * 256 + 100
            && zone.y.wrapping_add(zone.h) <= (self.max_y + 1) * 256 + 100
            && zone.z >= -32
            && zone.z <= 31
            && zone.w <= 1202
            && zone.h <= 1202
        {
            self.add_zone(zone);
        } else {
            log.push(format!(
                "111ERROR: not adding suspicious zone \"{}\" \"{}\" {},{},{} {}x{}",
                zone.name.as_deref().unwrap_or("null"),
                zone.type_.as_deref().unwrap_or("null"),
                zone.x,
                zone.y,
                zone.z,
                zone.w,
                zone.h
            ));
        }
    }

    /// zombie.iso.IsoMetaGrid.registerGeometryZone(String, String, int, String, KahluaTable, KahluaTable)
    #[allow(clippy::too_many_arguments)]
    pub fn register_geometry_zone_from_table(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        z: i32,
        geometry: Option<&str>,
        points_table: Option<&TableRef>,
        properties: Option<&TableRef>,
        log: &mut Vec<String>,
    ) -> R<Option<ZoneClass>> {
        let points_table = points_table.ok_or_else(npe)?;
        let mut points = Vec::new();
        let mut i = 0;
        while i < KahluaTableImpl::len(points_table)? {
            for k in [i + 1, i + 2] {
                match KahluaTableImpl::rawget_int(points_table, k)? {
                    Object::Number(d) => points.push(d as i32),
                    Object::Nil => return Err(npe()),
                    o => return Err(Throwable::class_cast(&o, "java.lang.Double")),
                }
            }
            i += 2;
        }
        let geometry_type = match geometry.ok_or_else(npe)? {
            "point" => ZoneGeometryType::Point,
            "polygon" => ZoneGeometryType::Polygon,
            "polyline" => ZoneGeometryType::Polyline,
            _ => {
                return Err(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some("unknown zone geometry type".into()),
                })
            }
        };
        let width = match properties {
            Some(p) if geometry_type == ZoneGeometryType::Polyline => {
                match KahluaTableImpl::rawget(p, &Object::str("LineWidth"))? {
                    Object::Number(d) => d as i32,
                    _ => 0,
                }
            }
            _ => 0,
        };
        let type_ = type_.ok_or_else(npe)?;
        self.register_geometry_zone(
            name,
            type_,
            z,
            geometry_type,
            &mut points,
            properties,
            width,
            log,
        )
    }

    /// zombie.iso.IsoMetaGrid.registerGeometryZone(String, String, int, ZoneGeometryType, TIntArrayList, KahluaTable,
    /// int): the box around the points, or around the outline of a wide polyline, then the registration for the type.
    /// `points` is emptied for a plain zone, as in the original.
    #[allow(clippy::too_many_arguments)]
    pub fn register_geometry_zone(
        &mut self,
        name: Option<&str>,
        type_: &str,
        z: i32,
        geometry_type: ZoneGeometryType,
        points: &mut Vec<i32>,
        properties: Option<&TableRef>,
        width: i32,
        log: &mut Vec<String>,
    ) -> R<Option<ZoneClass>> {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        if width > 0 {
            [min_x, min_y, max_x, max_y] = calculate_polyline_outline_bounds(points, width, log)?;
        } else {
            for p in points.as_chunks::<2>().0 {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
            }
        }
        let size = |min: i32, max: i32| max.wrapping_sub(min).wrapping_add(1);
        let mut zone = new_zone(
            name,
            Some(type_),
            [min_x, min_y, z, size(min_x, max_x), size(min_y, max_y)],
        );
        // The original sets the geometry of the first three kinds after registering them; the registration only reads
        // the box.
        zone.geometry_type = geometry_type;
        zone.points.clone_from(points);
        zone.polyline_width = width;
        match type_ {
            "Animal" => self.register_animal_zone_of(zone, properties),
            "Vehicle" | "ParkingStall" => self.register_vehicles_zone_of(zone, properties),
            "WorldGen" => self.register_world_gen_zone_of(zone, properties),
            _ => {
                self.register_zone_of(zone, log);
                points.clear();
                Ok(Some(ZoneClass::Zone))
            }
        }
    }

    /// The cells a vehicle, mannequin or world generation zone is listed in: those of the grid its box touches, made
    /// where missing.
    fn for_each_zone_cell(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        mut f: impl FnMut(&mut IsoMetaCell),
    ) {
        // (int) Math.ceil((x + w) / 256.0F)
        let cell_max_x = (x.wrapping_add(w) as f32 / 256.0).ceil() as i32;
        let cell_max_y = (y.wrapping_add(h) as f32 / 256.0).ceil() as i32;
        for yy in y / 256..cell_max_y {
            for xx in x / 256..cell_max_x {
                if xx >= self.min_x && xx <= self.max_x && yy >= self.min_y && yy <= self.max_y {
                    let (gx, gy) = (xx - self.min_x, yy - self.min_y);
                    if let Some(cell) = self.get_cell_or_create(gx, gy) {
                        f(cell);
                    }
                }
            }
        }
    }

    /// zombie.iso.IsoMetaGrid.registerVehiclesZone: null unless the type is "Vehicle" or "ParkingStall".
    pub fn register_vehicles_zone(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        r: [i32; 5],
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        if !matches!(type_.ok_or_else(npe)?, "Vehicle" | "ParkingStall") {
            return Ok(None);
        }
        self.register_vehicles_zone_of(new_zone(name, type_, r), properties)
    }

    fn register_vehicles_zone_of(
        &mut self,
        zone: Zone,
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        let zone = VehicleZone::new(zone, properties)?;
        let (r, b) = (
            VehicleZoneRef(self.vehicle_zones.len() as u32),
            box_of(&zone.zone),
        );
        self.vehicle_zones.push(zone);
        self.vehicles_zones.push(r);
        self.for_each_zone_cell(b, |c| c.vehicle_zones.push(r));
        Ok(Some(ZoneClass::VehicleZone))
    }

    /// zombie.iso.IsoMetaGrid.registerWorldGenZone: null unless the type is "WorldGen".
    pub fn register_world_gen_zone(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        r: [i32; 5],
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        if type_.ok_or_else(npe)? != "WorldGen" {
            return Ok(None);
        }
        self.register_world_gen_zone_of(new_zone(name, type_, r), properties)
    }

    fn register_world_gen_zone_of(
        &mut self,
        zone: Zone,
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        let zone = WorldGenZone::new(zone, bool_property(properties, "Rocks")?);
        let (r, b) = (
            WorldGenZoneRef(self.world_gen_zones.len() as u32),
            box_of(&zone.zone),
        );
        self.world_gen_zones.push(zone);
        self.for_each_zone_cell(b, |c| c.world_gen_zones.get_or_insert_default().push(r));
        Ok(Some(ZoneClass::WorldGenZone))
    }

    /// zombie.iso.IsoMetaGrid.registerMannequinZone: null unless the type is "Mannequin".
    pub fn register_mannequin_zone(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        r: [i32; 5],
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        if type_ != Some("Mannequin") {
            return Ok(None);
        }
        let zone = MannequinZone::new(new_zone(name, type_, r), properties)?;
        let (r, b) = (
            MannequinZoneRef(self.mannequin_zones.len() as u32),
            box_of(&zone.zone),
        );
        self.mannequin_zones.push(zone);
        self.for_each_zone_cell(b, |c| c.mannequin_zones.push(r));
        Ok(Some(ZoneClass::MannequinZone))
    }

    /// zombie.iso.IsoMetaGrid.registerAnimalZone(String, String, int, int, int, int, int, KahluaTable): null unless
    /// the type is "Animal"; the cells marked for a hot save (`addCellToSave`) are not modelled.
    pub fn register_new_animal_zone(
        &mut self,
        name: Option<&str>,
        type_: Option<&str>,
        r: [i32; 5],
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        if type_ != Some("Animal") {
            return Ok(None);
        }
        self.register_animal_zone_of(new_zone(name, type_, r), properties)
    }

    /// With zombie.characters.animals.AnimalZone(String, String, int, int, int, int, int, KahluaTable).
    fn register_animal_zone_of(
        &mut self,
        zone: Zone,
        properties: Option<&TableRef>,
    ) -> R<Option<ZoneClass>> {
        let mut animal = AnimalZone {
            zone,
            ..AnimalZone::default()
        };
        if let Some(p) = properties {
            animal.action = string_property(p, "Action")?;
            animal.animal_type = string_property(p, "AnimalType")?;
        }
        if let Some(b) = bool_property(properties, "SpawnAnimals")? {
            animal.spawn_animal = b;
        }
        self.register_animal_zone(animal);
        Ok(Some(ZoneClass::AnimalZone))
    }

    /// zombie.iso.IsoMetaGrid.registerRoomTone: into the cell of the square, which must exist.
    pub fn register_room_tone(
        &mut self,
        type_: Option<&str>,
        x: i32,
        y: i32,
        z: i32,
        properties: Option<&TableRef>,
    ) -> R<()> {
        if type_ == Some("RoomTone") {
            let p = properties.ok_or_else(npe)?;
            let room_tone = RoomTone {
                x,
                y,
                z,
                enum_value: KahluaTableImpl::rawget_str(p, "RoomTone")?,
                entire_building: KahluaTableImpl::rawget_bool(p, "EntireBuilding")?,
            };
            self.get_cell_data_mut(x / 256, y / 256)
                .ok_or_else(npe)?
                .room_tones
                .push(room_tone);
        }
        Ok(())
    }

    /// zombie.iso.IsoMetaGrid.checkVehiclesZones: a vehicle zone with the box of an earlier one leaves the list (not
    /// the cells). `log` takes the `DebugType.Vehicle` lines.
    pub fn check_vehicles_zones(&mut self, log: &mut Vec<String>) {
        let mut i = 0;
        while i < self.vehicles_zones.len() {
            let at = |k: usize| &self.vehicle_zones[self.vehicles_zones[k].0 as usize].zone;
            let a = at(i);
            let duplicate = (0..i)
                .map(at)
                .find(|b| a.x == b.x && a.y == b.y && a.h == b.h && a.w == b.w);
            if let Some(b) = duplicate {
                let text = |z: &Zone| {
                    format!(
                        "'{}':'{}' ({}, {})",
                        z.name.as_deref().unwrap_or("null"),
                        z.type_.as_deref().unwrap_or("null"),
                        z.x,
                        z.y
                    )
                };
                log.push(format!(
                    "checkVehiclesZones: ERROR! Zone {} duplicate with Zone {}",
                    text(a),
                    text(b)
                ));
                self.vehicles_zones.remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// zombie.iso.IsoMetaGrid.getZonesIntersecting(int, int, int, int, int, ArrayList), with the methods of the same
    /// name of IsoMetaCell and IsoMetaChunk.
    pub fn get_zones_intersecting(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        w: i32,
        h: i32,
    ) -> Vec<ZoneRef> {
        let mut result = Vec::new();
        for yy in y / 256..=(y + h) / 256 {
            for xx in x / 256..=(x + w) / 256 {
                for i in chunks_of_cell((x, y, w, h), xx, yy) {
                    let Some(chunk) = self.get_cell_data(xx, yy).and_then(|c| c.chunk(i)) else {
                        continue;
                    };
                    for r in chunk.zones().to_vec() {
                        if !result.contains(&r)
                            && self.zones[r.0 as usize].intersects(x, y, z, w, h)
                        {
                            result.push(r);
                        }
                    }
                }
            }
        }
        result
    }

    /// zombie.iso.IsoMetaGrid.removeZone's walk over the cells, with IsoMetaCell.removeZone.
    fn remove_zone_from_cells(&mut self, r: ZoneRef) {
        let b = box_of(&self.zones[r.0 as usize]);
        let (x, y, w, h) = b;
        for yy in y / 256..=(y + h) / 256 {
            for xx in x / 256..=(x + w) / 256 {
                if let Some(cell) = self.get_cell_data_mut(xx, yy) {
                    for i in chunks_of_cell(b, xx, yy) {
                        if let Some(chunk) = cell.chunk_mut(i) {
                            chunk.remove_zone(r);
                            cell.clear_chunk(i);
                        }
                    }
                }
            }
        }
    }

    /// zombie.iso.IsoMetaGrid.removeZonesForLotDirectory: what the zones registered so far have inside the 300x300
    /// cells of the map folder is cut out of them.
    pub fn remove_zones_for_lot_directory(&mut self, lot_dir: &str) -> R<()> {
        if self.zones.is_empty() {
            return Ok(());
        }
        let Some(m) = self
            .map_files
            .iter()
            .position(|m| java::equals_ignore_case(&m.map_directory_name, lot_dir))
        else {
            return Ok(());
        };
        let m = &self.map_files[m];
        let mut cells = Vec::new();
        for cell_y in m.min_cell300_y..=m.max_cell300_y {
            for cell_x in m.min_cell300_x..=m.max_cell300_x {
                if m.has_cell300(cell_x, cell_y) {
                    cells.push((cell_x, cell_y));
                }
            }
        }
        // `zones.remove(cut)` moves the later zones down, but the meta chunks hold positions here: removed zones stay in
        // the list until the end, then all positions are renewed at once.
        let mut removed = Vec::new();
        let result = cells
            .into_iter()
            .try_for_each(|(x, y)| self.remove_zones_for_cell(x, y, &mut removed));
        self.compact_zones(&removed);
        result
    }

    /// zombie.iso.IsoMetaGrid.removeZonesForCell. The special zones are looked up in the cell with the 300-cell's
    /// numbers, once per covered 256-cell, as in the original.
    fn remove_zones_for_cell(
        &mut self,
        cell300_x: i32,
        cell300_y: i32,
        removed: &mut Vec<ZoneRef>,
    ) -> R<()> {
        let (x, y) = (cell300_x * 300, cell300_y * 300);
        let mut clipper = Clipper::new();
        for cut in self.get_zones_intersecting(x, y, i32::MAX, 300, 300) {
            let diff = self.zones[cut.0 as usize]
                .difference(x, y, i32::MAX, 300, 300, &mut clipper)
                .map_err(|e| Throwable::Java {
                    class: e.0,
                    message: None,
                })?;
            if let Some(diff) = diff {
                self.remove_zone_from_cells(cut);
                removed.push(cut);
                for zone in diff {
                    self.add_zone(zone);
                }
            }
        }
        let cell = |v: i32| pz_math::coorddivision(v, 256);
        for _yy in cell(y)..=cell(y + 300) {
            for _xx in cell(x)..=cell(x + 300) {
                let Some(mut taken) = self.take_cell(cell300_x, cell300_y) else {
                    continue;
                };
                let c = std::sync::Arc::make_mut(&mut taken);
                let keep = |z: &mut Zone| !z.intersects(x, y, i32::MAX, 300, 300);
                c.vehicle_zones
                    .retain(|r| keep(&mut self.vehicle_zones[r.0 as usize].zone));
                c.mannequin_zones
                    .retain(|r| keep(&mut self.mannequin_zones[r.0 as usize].zone));
                if let Some(zones) = &mut c.world_gen_zones {
                    zones.retain(|r| keep(&mut self.world_gen_zones[r.0 as usize].zone));
                }
                self.put_cell(taken);
            }
        }
        Ok(())
    }

    /// Drops the `removed` zones from the list and renews the positions the meta chunks hold.
    fn compact_zones(&mut self, removed: &[ZoneRef]) {
        if removed.is_empty() {
            return;
        }
        let mut gone = vec![false; self.zones.len()];
        for r in removed {
            gone[r.0 as usize] = true;
        }
        let mut next = 0;
        let new_index: Vec<ZoneRef> = gone
            .iter()
            .map(|g| {
                let r = ZoneRef(next);
                next += u32::from(!g);
                r
            })
            .collect();
        let mut i = 0;
        self.zones.retain(|_| {
            i += 1;
            !gone[i - 1]
        });
        for y in self.min_y..=self.max_y {
            for x in self.min_x..=self.max_x {
                if let Some(cell) = self.get_cell_data_mut(x, y) {
                    for i in 0..1024 {
                        if let Some(c) = cell.chunk_mut(i) {
                            c.renumber_zones(&new_index);
                        }
                    }
                }
            }
        }
    }
}

fn box_of(z: &Zone) -> (i32, i32, i32, i32) {
    (z.x, z.y, z.w, z.h)
}

/// The chunk loop of zombie.iso.IsoMetaCell.removeZone and getZonesIntersecting: the indices of the cell's chunks the
/// box touches.
fn chunks_of_cell(
    (x, y, w, h): (i32, i32, i32, i32),
    cell_x: i32,
    cell_y: i32,
) -> impl Iterator<Item = usize> {
    let last = |v: i32| if v % 8 == 0 { v / 8 - 1 } else { v / 8 };
    let (first_x, first_y) = (cell_x * 32, cell_y * 32);
    let xs = (x / 8).max(first_x)..=last(x + w).min(first_x + 31);
    let ys = (y / 8).max(first_y)..=last(y + h).min(first_y + 31);
    ys.flat_map(move |yy| {
        xs.clone()
            .map(move |xx| (xx - first_x + (yy - first_y) * 32) as usize)
    })
}

/// `properties.rawget(key) instanceof Boolean b`
fn bool_property(properties: Option<&TableRef>, key: &str) -> R<Option<bool>> {
    let Some(p) = properties else {
        return Ok(None);
    };
    Ok(match KahluaTableImpl::rawget(p, &Object::str(key))? {
        Object::Boolean(b) => Some(b),
        _ => None,
    })
}

/// zombie.iso.IsoMetaGrid.calculatePolylineOutlineBounds: min x, min y, max x, max y; zeros when the native
/// ClipperOffset makes no polygon. The points go through the shared 3072-byte buffer; an outline that does not fit it
/// throws on the native side (as Clipper.triangulate does; not reached by the maps).
fn calculate_polyline_outline_bounds(
    points: &[i32],
    polyline_width: i32,
    log: &mut Vec<String>,
) -> R<[i32; 4]> {
    let overflow = || Throwable::Java {
        class: "java.nio.BufferOverflowException",
        message: None,
    };
    if points.len() * 4 > 3072 {
        return Err(overflow());
    }
    let dxy = if polyline_width % 2 == 0 { 0.0f32 } else { 0.5 };
    let pts: Vec<(f32, f32)> = points
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0] as f32 + dxy, p[1] as f32 + dxy))
        .collect();
    let Some(outline) = clipper_offset::polyline_outline(&pts, polyline_width as f32 / 2.0) else {
        log.push("Failed to generate polyline outline".into());
        return Ok([0; 4]);
    };
    if 2 + outline.len() * 4 > 3072 {
        return Err(overflow());
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, -f32::MAX, -f32::MAX);
    for p in outline.as_chunks::<2>().0 {
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    Ok([
        pz_math::floor(min_x) as i32,
        pz_math::floor(min_y) as i32,
        pz_math::ceil(max_x) as i32,
        pz_math::ceil(max_y) as i32,
    ])
}
