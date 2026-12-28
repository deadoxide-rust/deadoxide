//! Read-only saved vehicle geometry for the original door obstruction queries.
//! No physics controller is simulated here. The saved vehicles are resident until a session has them live
//! (`SceneState::set_live_vehicles`): then its vehicles are the only ones, and characters on foot collide with them.
use super::{double_door::DoubleDoorGroup, garage::GarageGroup, GetSquare, SaveFiles, SceneState};
use std::collections::BTreeMap;
use zomboid_engine::zombie::core::math::pz_math::fastfloor;
use zomboid_engine::zombie::pathfind::collide_with_obstacles::{
    resolve_collision, CollidingVehicle,
};
use zomboid_engine::zombie::vehicles::door_obstruction::SavedVehiclePolygons;

#[derive(Clone, Debug)]
struct SavedEntry {
    // Identity is required by the original geometry differential tests;
    // runtime obstruction queries only consume position and polygons.
    #[cfg(test)]
    id: i32,
    current: (i32, i32, i32),
    polygons: SavedVehiclePolygons,
}

#[derive(Clone, Debug, Default)]
pub(super) struct VehicleObstruction {
    chunks: BTreeMap<(i32, i32), Vec<SavedEntry>>,
    unknown: BTreeMap<(i32, i32), Vec<String>>,
    /// The session's vehicles, once it has them
    live: Option<Vec<CollidingVehicle>>,
}

impl SceneState {
    /// The session's vehicles as they are now: whether something changed.
    pub fn set_live_vehicles(&mut self, all: &[CollidingVehicle]) -> bool {
        self.vehicle_obstruction.set_live(all)
    }

    pub fn live_vehicles(&self) -> &[CollidingVehicle] {
        self.vehicle_obstruction.live.as_deref().unwrap_or_default()
    }

    /// The first part of IsoMovingObject.postupdate (PolygonalMap2.resolveCollision): where a character that wants
    /// to reach `to` may go.
    pub(super) fn vehicle_collision(
        &self,
        from: (f32, f32, f32),
        current: Option<(i32, i32, i32)>,
        to: (f32, f32),
    ) -> (f32, f32) {
        let live = self.live_vehicles();
        let square = current.and_then(|c| self.get_grid_square(c.0, c.1, c.2));
        let stairs = square.is_some_and(|s| s.has_stairs());
        resolve_collision(self, live, from, stairs, to)
    }

    /// A live vehicle on the straight way between two points
    pub(super) fn vehicle_on_line(&self, from: [f32; 2], to: [f32; 2], z: i32) -> bool {
        let live = self.vehicle_obstruction.live.as_deref();
        live.is_some_and(|l| l.iter().any(|v| v.blocks_line(from, to, z)))
    }
}

impl VehicleObstruction {
    /// The DB is opened read-only and closed before returning. Geometry is
    /// immutable; the caller can share/clone it across streaming snapshots.
    /// Unsupported vehicle records remain local to their chunk; queries
    /// fail closed when those chunks are resident and in the search range.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn load(save: &SaveFiles, offset: [f32; 2]) -> anyhow::Result<Self> {
        use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
        use zomboid_engine::zombie::vehicles::vehicles_db2::SqlStore;
        let path = save.dir.join("vehicles.db");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let store = SqlStore::open(&path).map_err(anyhow::Error::msg)?;
        let factory = InventoryItemFactory::new(
            &save.dictionary,
            &save.scripts,
            save.recorded_media.clone(),
            &save.recorded_media_lua,
        );
        let mut chunks = BTreeMap::new();
        let mut unknown: BTreeMap<(i32, i32), Vec<String>> = BTreeMap::new();
        for (wx, wy) in store.chunks().map_err(anyhow::Error::msg)? {
            let mut entries = Vec::new();
            let rows = match store.load_chunk(wx, wy) {
                Ok(rows) => rows,
                Err(e) => {
                    unknown
                        .entry((wx, wy))
                        .or_default()
                        .push(format!("vehicle chunk {wx},{wy}: {e}"));
                    continue;
                }
            };
            for row in rows {
                let entry = (|| -> Result<SavedEntry, String> {
                    let vehicle = row.load_vehicle(&factory)?;
                    let script = save
                        .scripts
                        .vehicles
                        .iter()
                        .find(|s| s.get_full_name() == vehicle.script_name)
                        .ok_or_else(|| format!("missing script {}", vehicle.script_name))?;
                    let polygons = SavedVehiclePolygons::from_saved(&vehicle, script, offset)
                        .ok_or_else(|| "invalid saved geometry".to_string())?;
                    // VehiclesDB2 loadChunk uses DB x/y for the current square
                    // (at level zero), while polygon coordinates use saved moving x/y/z.
                    let current = (
                        wx * 8 + (row.x - (wx * 8) as f32) as i32,
                        wy * 8 + (row.y - (wy * 8) as f32) as i32,
                        0,
                    );
                    Ok(SavedEntry {
                        #[cfg(test)]
                        id: row.id,
                        current,
                        polygons,
                    })
                })();
                match entry {
                    Ok(e) => entries.push(e),
                    Err(e) => unknown
                        .entry((wx, wy))
                        .or_default()
                        .push(format!("vehicle {} in chunk {wx},{wy}: {e}", row.id)),
                }
            }
            if !entries.is_empty() {
                chunks.insert((wx, wy), entries);
            }
        }
        Ok(Self {
            chunks,
            unknown,
            live: None,
        })
    }
    #[cfg(target_arch = "wasm32")]
    pub(super) fn load(_save: &SaveFiles, _offset: [f32; 2]) -> anyhow::Result<Self> {
        Err(anyhow::anyhow!(
            "saved vehicle DB loading requires native SQLite"
        ))
    }

    fn set_live(&mut self, all: &[CollidingVehicle]) -> bool {
        if self.live.as_deref() == Some(all) {
            return false;
        }
        self.unknown.clear();
        self.chunks.clear();
        for v in all {
            let quad =
                |q: &[zomboid_engine::zombie::iso::vector2::Vector2; 4]| q.map(|p| [p.x, p.y]);
            self.chunks.entry(v.chunk).or_default().push(SavedEntry {
                #[cfg(test)]
                id: 0,
                current: v.square,
                polygons: SavedVehiclePolygons {
                    body: quad(&v.poly),
                    shadow: quad(&v.shadow),
                    level: fastfloor(v.z),
                },
            });
        }
        self.live = Some(all.to_vec());
        true
    }

    fn any(
        &self,
        st: &SceneState,
        min_x: i32,
        min_y: i32,
        max_x: i32,
        max_y: i32,
        mut predicate: impl FnMut(&SavedVehiclePolygons) -> bool,
    ) -> Result<bool, String> {
        let mut unresolved = None;
        for cy in min_y..=max_y {
            for cx in min_x..=max_x {
                // Original searches currentCell.getChunk, not parked chunks.
                if !st.chunk_index.contains_key(&(cx, cy)) {
                    continue;
                }
                if let Some(errors) = self.unknown.get(&(cx, cy)) {
                    if unresolved.is_none() {
                        unresolved = Some(errors.join("; "));
                    }
                }
                if let Some(entries) = self.chunks.get(&(cx, cy)) {
                    for entry in entries {
                        let (x, y, z) = entry.current;
                        if st.get_grid_square(x, y, z).is_some() && predicate(&entry.polygons) {
                            return Ok(true);
                        }
                    }
                }
            }
        }
        match unresolved {
            Some(e) => Err(e),
            None => Ok(false),
        }
    }

    /// IsoDoor.isDoorObstructed: one owner square, shadow polygon, original
    /// (x-1)/8 truncation and ceil((x+1.0F)/8.0F) search.
    pub(super) fn ordinary(
        &self,
        st: &SceneState,
        (x, y, z): (i32, i32, i32),
    ) -> Result<bool, String> {
        if st.get_grid_square(x, y, z).is_none() {
            return Ok(false);
        }
        self.any(
            st,
            (x - 1) / 8,
            (y - 1) / 8,
            ((x as f32 + 1.0) / 8.0).ceil() as i32,
            ((y as f32 + 1.0) / 8.0).ceil() as i32,
            |p| p.ordinary_door_obstructed(x, y, z),
        )
    }

    /// Conservative resident approach admission: do not route through a
    /// saved vehicle body, even where its door-sweep shadow is narrower.
    pub(super) fn context_blocked(
        &self,
        st: &SceneState,
        (x, y, z): (i32, i32, i32),
    ) -> Result<bool, String> {
        if let Some(live) = &self.live {
            // LineClearCollideMain.canStandAtOld at the square's centre
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            return Ok(live.iter().any(|v| v.covers(cx, cy, z)));
        }
        self.any(
            st,
            (x - 8).div_euclid(8),
            (y - 8).div_euclid(8),
            (x + 8).div_euclid(8),
            (y + 8).div_euclid(8),
            |p| p.intersects_square(x, y, z) || p.intersects_square_with_shadow(x, y, z),
        )
    }

    /// IsoDoor.isDoubleDoorObstructed: sweep rectangle limited to the
    /// endpoint leaves present in the resident group.
    pub(super) fn double(&self, st: &SceneState, group: &DoubleDoorGroup) -> Result<bool, String> {
        let (x, y, z) = group.anchor;
        let left = group.parts.iter().any(|p| p.index == 1);
        let right = group.parts.iter().any(|p| p.index == 4);
        if !left && !right {
            return Ok(false);
        }
        let (min_x, min_y, max_x, max_y) = if group.north {
            (
                x + if left { 0 } else { 2 },
                y,
                x + if right { 4 } else { 2 },
                y + 2,
            )
        } else {
            (
                x,
                y - 3 + if right { 0 } else { 2 },
                x + 2,
                y + 1 - if left { 0 } else { 2 },
            )
        };
        let (cx0, cy0, cx1, cy1) = padded_chunks(min_x, min_y, max_x, max_y);
        self.any(st, cx0, cy0, cx1, cy1, |p| {
            p.double_door_obstructed(min_x, min_y, max_x, max_y, z)
        })
    }

    /// IsoDoor.isGarageDoorObstructed: only closing an open selected part;
    /// inclusive resident strip and body overlap on both sides of one edge.
    pub(super) fn garage(&self, st: &SceneState, group: &GarageGroup) -> Result<bool, String> {
        if !group.selected.open {
            return Ok(false);
        }
        let (x, y, z) = group.selected.square;
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (x, y, x, y);
        for p in &group.parts {
            min_x = min_x.min(p.square.0);
            min_y = min_y.min(p.square.1);
            max_x = max_x.max(p.square.0);
            max_y = max_y.max(p.square.1);
        }
        let (cx0, cy0, cx1, cy1) = padded_chunks(min_x, min_y, max_x, max_y);
        self.any(st, cx0, cy0, cx1, cy1, |p| {
            (min_y..=max_y)
                .any(|y| (min_x..=max_x).any(|x| p.garage_door_obstructed(x, y, z, group.north)))
        })
    }
}

fn padded_chunks(min_x: i32, min_y: i32, max_x: i32, max_y: i32) -> (i32, i32, i32, i32) {
    (
        fastfloor((min_x as f32 - 4.0) / 8.0),
        fastfloor((min_y as f32 - 4.0) / 8.0),
        ((max_x as f32 + 4.0) / 8.0).ceil() as i32,
        ((max_y as f32 + 4.0) / 8.0).ceil() as i32,
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn original_padded_chunk_bounds() {
        assert_eq!(padded_chunks(8, 8, 12, 10), (0, 0, 2, 2));
        assert_eq!(padded_chunks(-1, -1, 2, 2), (-1, -1, 1, 1));
    }
    #[test]
    #[ignore = "requires original VehicleDoorObstructionProbe output and installed assets"]
    fn original_vehicle_geometry_differential() -> anyhow::Result<()> {
        use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
        use zomboid_engine::zombie::vehicles::vehicles_db2::{SqlStore, VehicleBuffer};
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let dir = std::env::var("DEADOXIDE_VEHICLE_ORACLE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../target/oracle/vehicle-door-probe")
            });
        let save = SaveFiles::open(
            &root,
            &dir.join("fixture-save"),
            crate::scene::Arc::new(crate::scene::ScriptManager::load(&root).unwrap()),
        )?;
        let factory = InventoryItemFactory::new(
            &save.dictionary,
            &save.scripts,
            save.recorded_media.clone(),
            &save.recorded_media_lua,
        );
        let store = SqlStore::open(&save.dir.join("vehicles.db")).map_err(anyhow::Error::msg)?;
        let rows = store.load_chunk(1041, 1443).map_err(anyhow::Error::msg)?;
        assert_eq!(rows.len(), 4);
        let oracle = std::fs::read_to_string(dir.join("java.txt"))?;
        let mut offset = [0.0f32; 2];
        let mut current = None;
        let mut poses = 0;
        let mut queries = 0;
        let mut polygons = 0;
        let mut geometries = Vec::new();
        for line in oracle.lines() {
            let fields: Vec<_> = line.split_whitespace().collect();
            match fields.first().copied() {
                Some("OFFSET") => {
                    offset = [fields[1].parse()?, fields[2].parse()?];
                }
                Some("SCRIPT") => assert_eq!(fields[1], "Base.CarNormal"),
                Some("POSE") => {
                    let index: usize = fields[1].parse()?;
                    assert_eq!(index, poses);
                    let bytes = std::fs::read(dir.join(format!("vehicle-{index}.bin")))?;
                    let row = rows.iter().find(|r| r.id == index as i32 + 1).unwrap();
                    assert_eq!(row.bb, bytes);
                    let direct = VehicleBuffer {
                        id: row.id,
                        wx: row.wx,
                        wy: row.wy,
                        x: row.x,
                        y: row.y,
                        world_version: 249,
                        in_meta: false,
                        bb: bytes,
                    };
                    let vehicle = direct.load_vehicle(&factory).map_err(anyhow::Error::msg)?;
                    assert_eq!(
                        vehicle,
                        row.load_vehicle(&factory).map_err(anyhow::Error::msg)?
                    );
                    let pos = [
                        fields[2].parse::<f32>()?,
                        fields[3].parse()?,
                        fields[4].parse()?,
                    ];
                    let rot = [
                        fields[5].parse::<f32>()?,
                        fields[6].parse()?,
                        fields[7].parse()?,
                        fields[8].parse()?,
                    ];
                    assert_eq!([vehicle.moving.x, vehicle.moving.y, vehicle.moving.z], pos);
                    assert_eq!(vehicle.saved_rot.map(f32::to_bits), rot.map(f32::to_bits));
                    let script = save
                        .scripts
                        .vehicles
                        .iter()
                        .find(|s| s.get_full_name() == vehicle.script_name)
                        .unwrap();
                    let geometry =
                        SavedVehiclePolygons::from_saved(&vehicle, script, offset).unwrap();
                    assert_eq!(
                        geometry,
                        SavedVehiclePolygons::from_pose(pos, rot, script, offset).unwrap()
                    );
                    current = Some((index, geometry));
                    geometries.push(geometry);
                    poses += 1;
                }
                Some("BODY") | Some("SHADOW") => {
                    let (index, p) = current.unwrap();
                    let quad = if fields[0] == "BODY" {
                        p.body
                    } else {
                        p.shadow
                    };
                    let expected = fields[1..]
                        .iter()
                        .map(|s| u32::from_str_radix(s, 16))
                        .collect::<Result<Vec<_>, _>>()?;
                    let actual = quad
                        .iter()
                        .flatten()
                        .map(|x| x.to_bits())
                        .collect::<Vec<_>>();
                    assert_eq!(actual, expected, "pose {index} {}", fields[0]);
                    polygons += 1;
                }
                Some("Q") => {
                    let (index, p) = current.unwrap();
                    assert_eq!(fields[1].parse::<usize>()?, index);
                    let (x, y) = (fields[2].parse()?, fields[3].parse()?);
                    assert_eq!(
                        p.intersects_square(x, y, 0),
                        fields[4] == "1",
                        "body pose {index} at {x},{y}"
                    );
                    assert_eq!(
                        p.intersects_square_with_shadow(x, y, 0),
                        fields[5] == "1",
                        "shadow pose {index} at {x},{y}"
                    );
                    queries += 1;
                }
                _ => anyhow::bail!("unexpected vehicle oracle line {line}"),
            }
        }
        assert_eq!((poses, polygons, queries), (4, 8, 440));
        let loaded = VehicleObstruction::load(&save, offset)?;
        let entries = &loaded.chunks[&(1041, 1443)];
        assert_eq!(entries.len(), 4);
        for e in entries {
            assert_eq!(e.polygons, geometries[e.id as usize - 1]);
            assert_eq!(e.current, (8335, 11551, 0));
        }
        Ok(())
    }
    #[test]
    #[ignore = "requires isolated actual saved vehicle DB and installed assets"]
    fn real_saved_vehicle_geometry() {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT").unwrap());
        let dir = std::path::PathBuf::from(std::env::var("DEADOXIDE_VEHICLE_SAVE").unwrap());
        let save = SaveFiles::open(
            &root,
            &dir,
            crate::scene::Arc::new(crate::scene::ScriptManager::load(&root).unwrap()),
        )
        .unwrap();
        let geometry = VehicleObstruction::load(&save, [0.0, 0.0]).unwrap();
        assert!(
            !geometry.chunks.is_empty(),
            "fixture must contain actual saved vehicles"
        );
        for entries in geometry.chunks.values() {
            for e in entries {
                assert!(e.id > 0);
                let p = &e.polygons;
                let center = p
                    .body
                    .iter()
                    .fold([0.0f32; 2], |a, b| [a[0] + b[0] / 4.0, a[1] + b[1] / 4.0]);
                assert!(p.intersects_square(fastfloor(center[0]), fastfloor(center[1]), p.level));
                assert!(!p.intersects_square(
                    fastfloor(center[0]),
                    fastfloor(center[1]),
                    p.level + 1
                ));
            }
        }
    }
}
