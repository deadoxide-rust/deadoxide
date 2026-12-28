//! zombie.iso.IsoChunk.AddVehicles: the cars a new chunk spawns in its parking and traffic jam zones. They are made on
//! the World Streamer's thread as plain values (`SpawnedVehicle`); the main thread gives them their parts and physics
//! (BaseVehicle.createPhysics) once the chunk is in the world, as IsoChunk.loadInMainThread's vehicles get them.
//!
//! NOT PORTED: AddVehicles_ForTest (the "TestVehicles" zones of the developers' map) and the two debug options that
//! force a spawn (SystemDisabler.doVehiclesEverywhere, DebugOptions.vehicleSpawnEverywhere), which are off.
use std::f64::consts::PI;

use super::do_load_gridsquare::LoadedChunks;
use super::iso_chunk::IsoChunk;
use super::iso_directions::IsoDirections;
use super::iso_grid_square::IsoGridSquare;
use super::iso_meta_grid::IsoMetaGrid;
use super::sprite_details::iso_flag_type::IsoFlagType;
use super::vector2::Vector2;
use super::zones::vehicle_zone::VehicleZone;
use super::zones::zone::Zone;
use crate::java::JavaRandom;
use crate::java_fdlibm;
use crate::zombie::core::math::pz_math::{clamp, fastfloor};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::sandbox_options::{SandboxOptions, Value};
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::vehicles::spawned_vehicle::SpawnedVehicle;
use crate::zombie::vehicles::vehicle_script_of;
use crate::zombie::vehicles::vehicle_type::{VehicleType, VehicleTypes};

/// `(float) Math.PI`
const PI_F: f32 = PI as f32;

/// `while (angle > Math.PI * 2) angle = (float) (angle - Math.PI * 2)`
fn unwind(mut angle: f32) -> f32 {
    while f64::from(angle) > PI * 2.0 {
        angle = (f64::from(angle) - PI * 2.0) as f32;
    }
    angle
}

/// What spawning keeps between chunks.
#[derive(Default)]
pub struct VehicleSpawner {
    pub types: VehicleTypes,
    /// IsoChunk.BaseVehicleCheckedVehicles: where the vehicles stand. shortcut: the vehicles this thread spawned stay in
    /// it at the place they spawned (the original drops one that leaves the world and follows one that moves); give
    /// it the live places when a car driven away must free its stall for a chunk made later.
    pub checked: Vec<SpawnedVehicle>,
    /// What the original prints, for the caller to log
    pub log: Vec<String>,
}

/// The chunk being filled and what its cars are made from.
struct AddVehicles<'a, W, J: JavaRandom> {
    world: &'a W,
    chunk: &'a IsoChunk,
    meta: &'a IsoMetaGrid,
    scripts: &'a [VehicleScript],
    sandbox: &'a SandboxOptions,
    types: &'a VehicleTypes,
    checked: &'a mut Vec<SpawnedVehicle>,
    /// WorldSimulation.instance.offsetX and offsetY
    offset: [f32; 2],
    rand: &'a mut RandAbstract<J>,
    /// IsoChunk.vehicles
    vehicles: Vec<SpawnedVehicle>,
    log: &'a mut Vec<String>,
}

impl VehicleSpawner {
    /// zombie.iso.IsoChunk.AddVehicles without its last part (`addRandomCarCrash`, see `chunk_hooks`).
    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    pub fn add_vehicles<W: LoadedChunks, J: JavaRandom>(
        &mut self,
        world: &W,
        chunk: &IsoChunk,
        meta: &IsoMetaGrid,
        scripts: &[VehicleScript],
        sandbox: &SandboxOptions,
        rand: &mut RandAbstract<J>,
    ) -> Vec<SpawnedVehicle> {
        if sandbox.get_int("CarSpawnRate") == Some(1)
            || sandbox.get("EnableVehicles") == Some(&Value::Boolean(false))
        {
            return Vec::new();
        }
        let mut a = AddVehicles {
            world,
            chunk,
            meta,
            scripts,
            sandbox,
            types: &self.types,
            checked: &mut self.checked,
            offset: [(meta.min_x * 256) as f32, (meta.min_y * 256) as f32],
            rand,
            vehicles: Vec::new(),
            log: &mut self.log,
        };
        a.run();
        a.vehicles
    }
}

impl<W: LoadedChunks, J: JavaRandom> AddVehicles<'_, W, J> {
    fn run(&mut self) {
        let (wx, wy) = (self.chunk.wx, self.chunk.wy);
        let Some(cell) = self.meta.get_cell_data(wx / 32, wy / 32) else {
            return;
        };
        let traffic_jam = self.sandbox.get("TrafficJam") != Some(&Value::Boolean(false));
        for r in cell.vehicle_zones.clone() {
            let zone = self.meta.vehicle_zones[r.0 as usize].clone();
            let z = &zone.zone;
            if !(z.x + z.w >= wx * 8
                && z.y + z.h >= wy * 8
                && z.x < (wx + 1) * 8
                && z.y < (wy + 1) * 8)
            {
                continue;
            }
            let mut name = z.name.clone().unwrap_or_default();
            if name.is_empty() {
                name = z.type_.clone().unwrap_or_default();
            }
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            // String.replaceFirst("rtraffic", "traffic")
            let random = || name.replacen("rtraffic", "traffic", 1);
            if traffic_jam {
                if z.is_polyline() {
                    if is("TrafficJam") {
                        self.traffic_jam_polyline(z, &name);
                        continue;
                    }
                    if is("RTrafficJam") && self.rand.next(100) < 10 {
                        self.traffic_jam_polyline(z, &random());
                        continue;
                    }
                }
                use IsoDirections::{E, N, S, W};
                for (suffix, dir) in [("W", W), ("E", E), ("S", S), ("N", N)] {
                    if is(&format!("TrafficJam{suffix}")) {
                        self.traffic_jam(z, &name, dir);
                    }
                }
                for (suffix, dir) in [("W", W), ("E", E), ("S", S), ("N", N)] {
                    if is(&format!("RTrafficJam{suffix}")) && self.rand.next(100) < 10 {
                        self.traffic_jam(z, &random(), dir);
                    }
                }
            }
            if !name.to_lowercase().contains("trafficjam") {
                if name == "TestVehicles" {
                    self.log
                        .push("not ported: IsoChunk.AddVehicles_ForTest".into());
                } else if self.types.has_type_for_zone(&name) {
                    if z.is_polyline() {
                        self.on_zone_polyline(z, &name);
                    } else {
                        self.on_zone(&zone, &name);
                    }
                }
            }
        }
    }

    fn square(&self, x: i32, y: i32) -> Option<&IsoGridSquare> {
        self.chunk.get_grid_square(x, y, 0)
    }

    fn cant_find(&mut self, name: &str) {
        self.log.push(format!("Can't find car: {name}"));
    }

    /// `new BaseVehicle(cell)`, `setZone`, `setVehicleType` and, for `special`, `setDoColor(false)`.
    fn new_vehicle(&mut self, zone: &str, ty: &VehicleType, special: bool) -> SpawnedVehicle {
        let mut v = SpawnedVehicle::new(self.rand);
        v.zone = zone.to_string();
        v.vehicle_type = Some(ty.name.clone());
        if special && ty.is_special_car {
            v.do_color = false;
        }
        v
    }

    /// The alarm's chance of the sandbox option CarAlarm.
    fn alarm_chance(&self) -> i32 {
        match self.sandbox.get_int("CarAlarm").unwrap_or(4) {
            1 => -1,
            2 => 3,
            3 => 8,
            5 => 25,
            6 => 50,
            _ => 15,
        }
    }

    fn set_alarmed(v: &mut SpawnedVehicle) {
        v.vehicle.alarmed = true;
        v.vehicle.previously_entered = false;
    }

    fn set_rust(&mut self, v: &mut SpawnedVehicle, ty: &VehicleType) {
        let rust_chance = 100.0 - (ty.base_vehicle_quality * 120.0).min(100.0);
        v.vehicle.rust = if (self.rand.next(100) as f32) < rust_chance {
            1.0
        } else {
            0.0
        };
    }

    /// zombie.iso.IsoChunk.AddVehicles_OnZone
    fn on_zone(&mut self, vehicle_zone: &VehicleZone, zone_name: &str) {
        use IsoDirections::{E, N, S, W};
        let zone = &vehicle_zone.zone;
        let types = self.types;
        let mut dir = N;
        let mut stall_wid = 3;
        let mut stall_len = 4;
        if (zone.w == stall_len || zone.w == stall_len + 1 || zone.w == stall_len + 2)
            && (zone.h <= stall_wid || zone.h >= stall_len + 2)
        {
            dir = W;
        }
        stall_len = 5;
        if let Some(d) = vehicle_zone.dir {
            dir = d;
        }
        if dir != N && dir != S {
            stall_len = 3;
            stall_wid = 5;
        }
        let (wx, wy) = (self.chunk.wx, self.chunk.wy);
        let (len, wid) = (stall_len as f32, stall_wid as f32);
        let mut y_offset = (zone.y - wy * 8) as f32 + len / 2.0;
        while y_offset < 0.0 {
            y_offset += len;
        }
        let mut x_offset = (zone.x - wx * 8) as f32 + wid / 2.0;
        while x_offset < 0.0 {
            x_offset += wid;
        }
        let mut y = y_offset;
        while y < 8.0 && (wy * 8) as f32 + y < (zone.y + zone.h) as f32 {
            let mut next_x = x_offset;
            while next_x < 8.0 && (wx * 8) as f32 + next_x < (zone.x + zone.w) as f32 {
                let x = next_x;
                next_x += wid;
                let (fx, fy) = (fastfloor(x), fastfloor(y));
                let Some(sq) = self.square(fx, fy) else {
                    continue;
                };
                let mut sq = (sq.x, sq.y, sq.z);
                let Some(ty) = types.get_random_vehicle_type(zone_name, true, self.rand) else {
                    self.cant_find(zone_name);
                    break;
                };
                let mut chance = ty.spawn_rate;
                match self.sandbox.get_int("CarSpawnRate").unwrap_or(4) {
                    2 => chance = f64::from(chance as f32 / 10.0).ceil() as i32,
                    3 => chance = f64::from(chance as f32 / 1.5).ceil() as i32,
                    5 => chance *= 2,
                    _ => {}
                }
                if ty.force_spawn {
                    chance = 100;
                }
                if self.rand.next(100) > chance {
                    continue;
                }
                let mut v = self.new_vehicle(zone_name, ty, true);
                if !self.randomize_model(&mut v, zone_name, ty) {
                    self.log.push(format!(
                        "Problem with Vehicle spawning: {zone_name} {}",
                        ty.name
                    ));
                    return;
                }
                let alarm_chance = self.alarm_chance();
                let script_name = v.vehicle.script_name.to_lowercase();
                let wrecked = script_name.contains("burnt") || script_name.contains("smashed");
                if self.rand.next(100) < alarm_chance && !wrecked {
                    Self::set_alarmed(&mut v);
                }
                let vehicle_dir = if vehicle_zone.is_face_direction() {
                    dir
                } else if dir != N && dir != S {
                    if self.rand.next(2) == 0 {
                        W
                    } else {
                        E
                    }
                } else if self.rand.next(2) == 0 {
                    N
                } else {
                    S
                };
                v.set_dir(vehicle_dir);
                let mut angle = unwind(vehicle_dir.to_angle() + PI_F);
                if ty.random_angle {
                    angle = self.rand.next_float(0.0, (PI * 2.0) as f32);
                }
                v.set_angle(angle);
                let vehicle_length = self.script(&v).map_or(0.0, |s| s.extents.z);
                let (mut vx, mut vy) = (sq.0 as f32 + 0.5, sq.1 as f32 + 0.5);
                let whole = |half: f32| (half as i32) as f32;
                match dir {
                    N => {
                        vx = sq.0 as f32 + wid / 2.0 - whole(wid / 2.0);
                        vy = zone.y as f32 + vehicle_length / 2.0 + 0.5;
                        if vy >= (sq.1 + 1) as f32 && fy < 7 && self.square(fx, fy + 1).is_some() {
                            sq.1 += 1;
                        }
                    }
                    S => {
                        vx = sq.0 as f32 + wid / 2.0 - whole(wid / 2.0);
                        vy = (zone.y + zone.h) as f32 - vehicle_length / 2.0 - 0.5;
                        if vy < sq.1 as f32 && fy > 0 && self.square(fx, fy - 1).is_some() {
                            sq.1 -= 1;
                        }
                    }
                    W => {
                        vx = zone.x as f32 + vehicle_length / 2.0 + 0.5;
                        vy = sq.1 as f32 + len / 2.0 - whole(len / 2.0);
                        if vx >= (sq.0 + 1) as f32 && fx < 7 && self.square(fx + 1, fy).is_some() {
                            sq.0 += 1;
                        }
                    }
                    E => {
                        vx = (zone.x + zone.w) as f32 - vehicle_length / 2.0 - 0.5;
                        vy = sq.1 as f32 + len / 2.0 - whole(len / 2.0);
                        if vx < sq.0 as f32 && fx > 0 && self.square(fx - 1, fy).is_some() {
                            sq.0 -= 1;
                        }
                    }
                    _ => {}
                }
                (vx, vy) = inside(vx, vy, sq);
                v.set_position([vx, vy, sq.2 as f32], self.offset);
                self.set_rust(&mut v, ty);
                self.add_if_valid(v);
                if ty.chance_of_over_car > 0 && self.rand.next(100) <= ty.chance_of_over_car {
                    self.spawn_vehicle_random_angle(sq, zone, zone_name);
                }
            }
            y += len;
        }
    }

    /// zombie.iso.IsoChunk.AddVehicles_OnZonePolyline
    fn on_zone_polyline(&mut self, zone: &Zone, zone_name: &str) {
        let types = self.types;
        let n = zone.points.len();
        let (wx, wy) = (self.chunk.wx, self.chunk.wy);
        let mut i = 0;
        while i + 2 < n {
            let (x1, y1) = (zone.points[i], zone.points[i + 1]);
            let (x2, y2) = (zone.points[(i + 2) % n], zone.points[(i + 3) % n]);
            i += 2;
            let v2 = Vector2::new((x2 - x1) as f32, (y2 - y1) as f32);
            let mut next_d = 2.5f32;
            while next_d < v2.get_length() {
                let d = next_d;
                next_d += 5.0;
                let vx = x1 as f32 + v2.x / v2.get_length() * d;
                let vy = y1 as f32 + v2.y / v2.get_length() * d;
                if !(vx >= (wx * 8) as f32
                    && vy >= (wy * 8) as f32
                    && vx < ((wx + 1) * 8) as f32
                    && vy < ((wy + 1) * 8) as f32)
                {
                    continue;
                }
                let Some(ty) = types.get_random_vehicle_type(zone_name, true, self.rand) else {
                    self.cant_find(zone_name);
                    return;
                };
                let mut v = self.new_vehicle(zone_name, ty, true);
                if !self.randomize_model(&mut v, zone_name, ty) {
                    self.log.push(format!(
                        "Problem with Vehicle spawning: {zone_name} {}",
                        ty.name
                    ));
                    return;
                }
                let alarm_chance = self.alarm_chance();
                if self.rand.next(100) < alarm_chance {
                    Self::set_alarmed(&mut v);
                }
                let mut unit = v2;
                unit.normalize();
                v.set_dir(IsoDirections::from_angle_xy(unit.x, unit.y));
                let mut angle = unwind(unit.get_direction_neg() + 0.0);
                if ty.random_angle {
                    angle = self.rand.next_float(0.0, (PI * 2.0) as f32);
                }
                v.set_angle(angle);
                // a null square is an exception in the original, which ends the chunk's AddVehicles
                let Some(sq) = self.square(fastfloor(vx) - wx * 8, fastfloor(vy) - wy * 8) else {
                    return;
                };
                let sq = (sq.x, sq.y, sq.z);
                let (vx, vy) = inside(vx, vy, sq);
                v.set_position([vx, vy, sq.2 as f32], self.offset);
                self.set_rust(&mut v, ty);
                self.add_if_valid(v);
            }
        }
    }

    /// zombie.iso.IsoChunk.spawnVehicleRandomAngle
    fn spawn_vehicle_random_angle(&mut self, sq: (i32, i32, i32), zone: &Zone, zone_name: &str) {
        use IsoDirections::{E, N, S, W};
        let types = self.types;
        let mut north = true;
        let mut stall_wid = 3;
        let mut stall_len = 4;
        if (zone.w == stall_len || zone.w == stall_len + 1 || zone.w == stall_len + 2)
            && (zone.h <= stall_wid || zone.h >= stall_len + 2)
        {
            north = false;
        }
        stall_len = 5;
        if !north {
            stall_len = 3;
            stall_wid = 5;
        }
        let Some(ty) = types.get_random_vehicle_type(zone_name, true, self.rand) else {
            self.cant_find(zone_name);
            return;
        };
        // no setVehicleType here
        let mut v = SpawnedVehicle::new(self.rand);
        v.zone = zone_name.to_string();
        if !self.randomize_model(&mut v, zone_name, ty) {
            return;
        }
        let first = self.rand.next(2) == 0;
        v.set_dir(match (north, first) {
            (true, true) => N,
            (true, false) => S,
            (false, true) => W,
            (false, false) => E,
        });
        let angle = self.rand.next_float(0.0, (PI * 2.0) as f32);
        v.set_angle(angle);
        let (len, wid) = (stall_len as f32, stall_wid as f32);
        let (x, y) = if north {
            (
                sq.0 as f32 + wid / 2.0 - ((wid / 2.0) as i32) as f32,
                sq.1 as f32,
            )
        } else {
            (
                sq.0 as f32,
                sq.1 as f32 + len / 2.0 - ((len / 2.0) as i32) as f32,
            )
        };
        v.set_position([x, y, sq.2 as f32], self.offset);
        self.add_if_valid(v);
    }

    /// zombie.iso.IsoChunk.RandomizeModel
    fn randomize_model(&mut self, v: &mut SpawnedVehicle, name: &str, ty: &VehicleType) -> bool {
        if ty.vehicles_definition.is_empty() {
            self.log
                .push(format!("no vehicle definition found for {name}"));
            return false;
        }
        let rand = self.rand.next_float(0.0, 100.0);
        let mut current_index = 0.0f32;
        let mut definition = &ty.vehicles_definition[0];
        for d in &ty.vehicles_definition {
            definition = d;
            current_index += d.spawn_chance;
            if rand < current_index {
                break;
            }
        }
        let script_name = &definition.vehicle_type;
        let Some(script) = vehicle_script_of(self.scripts, script_name) else {
            self.log.push(format!(
                "no such vehicle script \"{script_name}\" in IsoChunk.RandomizeModel"
            ));
            return false;
        };
        v.set_script(script, self.rand);
        let count = script.skins.len() as i32;
        let index = if definition.index > -1 {
            definition.index
        } else {
            self.rand.next(count)
        };
        v.set_skin_index(index, count);
        true
    }

    /// zombie.iso.IsoChunk.AddVehicles_TrafficJam_W, _E, _S and _N: they differ in the direction of the lane and in
    /// how far from the jam's head a car is turned.
    fn traffic_jam(&mut self, zone: &Zone, zone_name: &str, dir: IsoDirections) {
        use IsoDirections::{E, N, S, W};
        let types = self.types;
        let along_x = matches!(dir, W | E);
        let (wx, wy) = (self.chunk.wx, self.chunk.wy);
        let (first_y, step_y, first_x, step_x) = if along_x { (1, 3, 3, 6) } else { (3, 6, 1, 3) };
        let mut y_offset = zone.y - wy * 8 + first_y;
        while y_offset < 0 {
            y_offset += step_y;
        }
        let mut x_offset = zone.x - wx * 8 + first_x;
        while x_offset < 0 {
            x_offset += step_x;
        }
        let mut y = y_offset;
        while y < 8 && wy * 8 + y < zone.y + zone.h {
            let mut x = x_offset;
            while x < 8 && wx * 8 + x < zone.x + zone.w {
                if let Some(sq) = self.square(x, y).map(|s| (s.x, s.y, s.z)) {
                    let Some(ty) = types.get_random_vehicle_type(zone_name, true, self.rand) else {
                        self.cant_find(zone_name);
                        break;
                    };
                    if self.rand.next(100) <= 80 {
                        let mut v = self.new_vehicle("TrafficJam", ty, false);
                        if !self.randomize_model(&mut v, zone_name, ty) {
                            return;
                        }
                        self.set_script_again(&mut v);
                        let px = sq.0 as f32 + self.rand.next_float(0.0, 1.0);
                        let py = sq.1 as f32 + self.rand.next_float(0.0, 1.0);
                        v.set_position([px, py, sq.2 as f32], self.offset);
                        if self.is_good_vehicle_pos(&v) {
                            self.random_skin_but_last(&mut v);
                            v.set_dir(dir);
                            let dist = match dir {
                                W => zone.x + zone.w - sq.0,
                                E => zone.x + zone.w - sq.0 - zone.w,
                                S => zone.y + zone.h - sq.1 - zone.h,
                                N => zone.y + zone.h - sq.1,
                                _ => 0,
                            };
                            let mut dist = dist.abs() as f32;
                            dist /= 20.0;
                            dist = dist.min(2.0);
                            let angle =
                                v.dir().to_angle() + PI_F - 0.25 + self.rand.next_float(0.0, dist);
                            v.set_angle(unwind(angle));
                            self.add_if_valid(v);
                        }
                    }
                }
                x += step_x + self.rand.next(1);
            }
            y += step_y
                + if along_x {
                    self.rand.next(1)
                } else {
                    self.rand.next_range(-1, 1)
                };
        }
    }

    /// `v.setScript()`: the same script once more (its colour is drawn again).
    fn set_script_again(&mut self, v: &mut SpawnedVehicle) {
        if let Some(script) = vehicle_script_of(self.scripts, &v.vehicle.script_name) {
            v.set_script(script, self.rand);
        }
    }

    /// `v.setSkinIndex(Rand.Next(v.getSkinCount() - 1))`
    fn random_skin_but_last(&mut self, v: &mut SpawnedVehicle) {
        let count = self.script(v).map_or(0, |s| s.skins.len() as i32);
        let index = self.rand.next(count - 1);
        v.set_skin_index(index, count);
    }

    /// zombie.iso.IsoChunk.AddVehicles_TrafficJam_Polyline
    fn traffic_jam_polyline(&mut self, zone: &Zone, zone_name: &str) {
        let length = |x: i32, y: i32| {
            let (x, y) = (x as f32, y as f32);
            java_fdlibm::sqrt(f64::from(x * x + y * y)) as f32
        };
        // zombie.iso.zones.Zone.getPolylineLength
        let mut zone_length = 0.0f32;
        for i in (0..zone.points.len().saturating_sub(2)).step_by(2) {
            let p = &zone.points[i..i + 4];
            zone_length += length(p[2] - p[0], p[3] - p[1]);
        }
        let mut distance_to_segment_start = 0.0f32;
        for i in (0..zone.points.len().saturating_sub(2)).step_by(2) {
            let p = &zone.points[i..i + 4];
            let (x1, y1) = (p[0] as f32, p[1] as f32);
            let v2 = Vector2::new((p[2] - p[0]) as f32, (p[3] - p[1]) as f32);
            let len = v2.get_length();
            // Vector2.tangent, then normalize
            let (sin, cos) = (java_fdlibm::sin(PI / 2.0), java_fdlibm::cos(PI / 2.0));
            let (x, y) = (f64::from(v2.x), f64::from(v2.y));
            let mut perp = Vector2::new((x * cos - y * sin) as f32, (x * sin + y * cos) as f32);
            perp.normalize();
            let distance_to_spawn_point = distance_to_segment_start;
            distance_to_segment_start += len;
            let half = zone.polyline_width as f32 / 2.0;
            let mut d = 3.0f32;
            while d <= len - 3.0 {
                let spawn = |a: &mut Self, spread: f32, across: f32, side: f32| {
                    let along = clamp(d + a.rand.next_float(-spread, spread), 3.0, len - 3.0);
                    // the centre lane draws its distance to the side after the one along the road
                    let across = if side == 0.0 {
                        a.rand.next_float(-1.0, 1.0)
                    } else {
                        across
                    };
                    let (px, py) = if side < 0.0 {
                        (-(perp.x * across), -(perp.y * across))
                    } else {
                        (perp.x * across, perp.y * across)
                    };
                    let x = x1 + v2.x / len * along + px;
                    let y = y1 + v2.y / len * along + py;
                    let distance = distance_to_spawn_point + along;
                    a.try_add_traffic_jam(zone_name, x, y, &v2, distance, zone_length);
                };
                spawn(self, 1.0, 0.0, 0.0);
                let mut dp = 2.0f32;
                while dp + 1.5 <= half {
                    for side in [1.0, -1.0] {
                        let across = dp + self.rand.next_float(-1.0, 1.0);
                        if across + 1.5 <= half {
                            spawn(self, 2.0, across, side);
                        }
                    }
                    dp += 2.0;
                }
                d += (6 + self.rand.next_range(-1, 1)) as f32;
            }
        }
    }

    /// zombie.iso.IsoChunk.TryAddVehicle_TrafficJam
    fn try_add_traffic_jam(
        &mut self,
        zone_name: &str,
        spawn_x: f32,
        spawn_y: f32,
        v2: &Vector2,
        distance_to_spawn_point: f32,
        zone_length: f32,
    ) {
        let types = self.types;
        let (wx, wy) = (self.chunk.wx, self.chunk.wy);
        if spawn_x < (wx * 8) as f32
            || spawn_x >= ((wx + 1) * 8) as f32
            || spawn_y < (wy * 8) as f32
            || spawn_y >= ((wy + 1) * 8) as f32
        {
            return;
        }
        let Some(z) = self
            .square(fastfloor(spawn_x) - wx * 8, fastfloor(spawn_y) - wy * 8)
            .map(|s| s.z)
        else {
            return;
        };
        let Some(ty) = types.get_random_vehicle_type(&format!("{zone_name}W"), true, self.rand)
        else {
            self.cant_find(zone_name);
            return;
        };
        if self.rand.next(100) > 80 {
            return;
        }
        let mut v = self.new_vehicle("TrafficJam", ty, false);
        if !self.randomize_model(&mut v, zone_name, ty) {
            return;
        }
        self.set_script_again(&mut v);
        let mut unit = *v2;
        unit.normalize();
        v.set_dir(IsoDirections::from_angle_xy(unit.x, unit.y));
        let mut angle = unit.get_direction_neg();
        let r = 90.0 * (distance_to_spawn_point / zone_length);
        angle += self.rand.next_float(-r, r) * (PI / 180.0) as f32;
        v.set_angle(unwind(angle));
        v.set_position([spawn_x, spawn_y, z as f32], self.offset);
        if self.is_good_vehicle_pos(&v) {
            self.random_skin_but_last(&mut v);
            self.add_if_valid(v);
        }
    }

    fn script(&self, v: &SpawnedVehicle) -> Option<&VehicleScript> {
        vehicle_script_of(self.scripts, &v.vehicle.script_name)
    }

    /// zombie.vehicles.BaseVehicle.testCollisionWithVehicle
    fn collide(&self, a: &SpawnedVehicle, b: &SpawnedVehicle) -> bool {
        match (self.script(a), self.script(b)) {
            (Some(sa), Some(sb)) => a.test_collision_with_vehicle(sa, b, sb, self.offset),
            _ => false,
        }
    }

    /// zombie.iso.IsoChunk.isGoodVehiclePos
    fn is_good_vehicle_pos(&self, v: &SpawnedVehicle) -> bool {
        let m = &v.vehicle.moving;
        let min = |c: f32| (fastfloor(c) - 4) / 8 - 1;
        let max = |c: f32| f64::from((c + 4.0) / 8.0).ceil() as i32 + 1;
        for cy in min(m.y)..max(m.y) {
            for cx in min(m.x)..max(m.x) {
                let vehicles = if (cx, cy) == (self.chunk.wx, self.chunk.wy) {
                    &self.vehicles
                } else if let Some(c) = self.world.chunk(cx, cy) {
                    &c.vehicles
                } else {
                    continue;
                };
                for v2 in vehicles {
                    if fastfloor(v2.vehicle.moving.z) == fastfloor(m.z) && self.collide(v, v2) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `if (doSpawnedVehiclesInInvalidPosition(v)) this.vehicles.add(v)`
    fn add_if_valid(&mut self, v: SpawnedVehicle) {
        let m = &v.vehicle.moving;
        let (x, y, z) = (fastfloor(m.x), fastfloor(m.y), fastfloor(m.z));
        let Some(sq) = self.world.square(x, y, z) else {
            return;
        };
        if self.vehicle_zone_at(x, y, z).is_none() && !sq.properties.has(IsoFlagType::exterior) {
            return;
        }
        if self.checked.iter().any(|c| self.collide(c, &v)) {
            return;
        }
        self.checked.push(v.clone());
        self.vehicles.push(v);
    }

    /// zombie.iso.IsoMetaGrid.getVehicleZoneAt
    fn vehicle_zone_at(&self, x: i32, y: i32, z: i32) -> Option<&VehicleZone> {
        let zones = &self.meta.get_cell_data(x / 256, y / 256)?.vehicle_zones;
        let mut zones = zones.iter().map(|r| &self.meta.vehicle_zones[r.0 as usize]);
        zones.find(|v| v.zone.clone().contains(x, y, z))
    }
}

/// The car's centre kept within its square.
fn inside(mut vx: f32, mut vy: f32, sq: (i32, i32, i32)) -> (f32, f32) {
    let (x, y) = (sq.0 as f32, sq.1 as f32);
    if vx < x + 0.005 {
        vx = x + 0.005;
    }
    if vx > (sq.0 + 1) as f32 - 0.005 {
        vx = (sq.0 + 1) as f32 - 0.005;
    }
    if vy < y + 0.005 {
        vy = y + 0.005;
    }
    if vy > (sq.1 + 1) as f32 - 0.005 {
        vy = (sq.1 + 1) as f32 - 0.005;
    }
    (vx, vy)
}
