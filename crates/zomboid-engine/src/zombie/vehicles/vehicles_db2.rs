//! zombie.vehicles.VehiclesDB2: the save's vehicle store (`vehicles.db`, one row per vehicle with its chunk, position
//! and the bytes `BaseVehicle.save` wrote). `init` makes and repairs the file.
#[cfg(not(target_arch = "wasm32"))]
use std::collections::{BTreeSet, HashMap};

use super::base_vehicle::BaseVehicle;
use crate::java_nio::ByteBuffer;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::iso::iso_chunk::IsoChunk;

/// zombie.iso.IsoObject.factoryVehicle: the class id `IsoMovingObject.save` writes for a vehicle.
pub const FACTORY_VEHICLE_CLASS_ID: i8 = 33;

/// zombie.vehicles.VehiclesDB2.VehicleBuffer: one row of the store.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleBuffer {
    pub id: i32,
    pub wx: i32,
    pub wy: i32,
    pub x: f32,
    pub y: f32,
    pub world_version: i32,
    pub in_meta: bool,
    pub bb: Vec<u8>,
}

impl VehicleBuffer {
    /// zombie.vehicles.VehiclesDB2.QueueLoadChunk.vehicleLoaded: `new BaseVehicle(cell)`, then `load` from the bytes
    /// after the serialise flag and class id. On an error the original logs it and deletes the row from the store.
    pub fn load_vehicle(&self, factory: &dyn ItemFactory) -> Result<BaseVehicle, String> {
        let mut b = ByteBuffer::wrap(&self.bb);
        b.set_position(2)?;
        BaseVehicle::load(&mut b, self.world_version, factory)
    }

    /// zombie.vehicles.VehiclesDB2.VehicleBuffer.set: `vehicle` as the row `id`. The original only logs a position off
    /// the map.
    pub fn of(
        id: i32,
        vehicle: &BaseVehicle,
        in_meta: bool,
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<Self, String> {
        let (x, y) = (vehicle.moving.x, vehicle.moving.y);
        Ok(VehicleBuffer {
            id,
            wx: fastfloor(x / 8.0),
            wy: fastfloor(y / 8.0),
            x,
            y,
            world_version: crate::zombie::iso::chunk_save::WORLD_VERSION,
            in_meta,
            bb: vehicle.save(factory, not_written)?,
        })
    }
}

/// zombie.vehicles.VehiclesDB2.SQLStore: `create`, the repair and the reading.
#[cfg(not(target_arch = "wasm32"))]
pub struct SqlStore {
    pub conn: rusqlite::Connection,
}

#[cfg(not(target_arch = "wasm32"))]
impl SqlStore {
    /// zombie.vehicles.VehiclesDB2.SQLStore.create: the save folder and `vehicles.db` (with its table and indexes)
    /// made when absent, the connection, the TRUNCATE journal, and the `inMeta` column added to an older table (an
    /// SQLException there goes to `log`; committed at once, by the original with its next write). Err where the
    /// original logs "failed to create vehicles database" and calls `System.exit(1)`. NOT PORTED: File.setReadable/setExecutable/setWritable; `setAutoCommit(false)` is an explicit
    /// transaction around the one write (`repair_stored_vehicle_chunks`), so no read lock is held between calls.
    pub fn create(dir: &std::path::Path, log: &mut Vec<String>) -> Result<Self, String> {
        let failed = |e: String| format!("failed to create vehicles database: {e}");
        if !dir.exists() {
            // File.mkdirs gives false on a failure, ignored: createNewFile then fails
            let _ = std::fs::create_dir_all(dir);
        }
        let db = dir.join("vehicles.db");
        let is_new = !db.exists();
        let conn = rusqlite::Connection::open(&db).map_err(|e| failed(e.to_string()))?;
        if is_new {
            for sql in [
                "CREATE TABLE vehicles (id   INTEGER PRIMARY KEY NOT NULL,wx    INTEGER,wy    INTEGER,x    FLOAT,y    FLOAT,inMeta BOOLEAN NULL DEFAULT FALSE,worldversion    INTEGER,data BLOB);",
                "CREATE INDEX ivwx ON vehicles (wx);",
                "CREATE INDEX ivwy ON vehicles (wy);",
            ] {
                conn.execute(sql, []).map_err(|e| failed(e.to_string()))?;
            }
        }
        conn.query_row("PRAGMA JOURNAL_MODE=TRUNCATE;", [], |_| Ok(()))
            .map_err(|e| failed(e.to_string()))?;
        // DatabaseMetaData.getColumns(null, null, "vehicles", "inMeta"): no row, no column
        let added = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('vehicles') WHERE name LIKE 'inMeta'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .and_then(|n| {
                if n == 0 {
                    conn.execute(
                        "ALTER TABLE 'vehicles' ADD 'inMeta' BOOLEAN NULL DEFAULT FALSE",
                        [],
                    )?;
                }
                Ok(())
            });
        if let Err(e) = added {
            log.push(format!("java.sql.SQLException: {e}"));
        }
        Ok(SqlStore { conn })
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.repairStoredVehicleChunks: a row whose `wx`, `wy` are not the chunk of its
    /// `x`, `y` is logged and corrected; one with a non-finite position is only logged. The casts are what
    /// ResultSet.getInt / getFloat make of any stored value (NULL is 0).
    fn repair_stored_vehicle_chunks(&mut self, log: &mut Vec<String>) -> rusqlite::Result<()> {
        let float = |v: f32| {
            crate::java_formatter::format(
                "%f",
                &[crate::java_formatter::FormatArg::Double(f64::from(v))],
            )
            .unwrap_or_else(|_| v.to_string())
        };
        let mut repair_list: Vec<(i32, i32, i32)> = Vec::new();
        {
            let mut st = self.conn.prepare(
                "SELECT CAST(wx AS INTEGER), CAST(wy AS INTEGER), CAST(x AS REAL), CAST(y AS REAL), id FROM vehicles",
            )?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let wx = r.get::<_, Option<i64>>(0)?.unwrap_or(0) as i32;
                let wy = r.get::<_, Option<i64>>(1)?.unwrap_or(0) as i32;
                let x = r.get::<_, Option<f64>>(2)?.unwrap_or(0.0) as f32;
                let y = r.get::<_, Option<f64>>(3)?.unwrap_or(0.0) as f32;
                let id = r.get::<_, i64>(4)? as i32;
                if x.is_finite() && y.is_finite() {
                    let actual_wx = fastfloor(x / 8.0);
                    let actual_wy = fastfloor(y / 8.0);
                    if wx != actual_wx || wy != actual_wy {
                        log.push(format!(
                            "vehicle {id} has invalid chunk coordinates x={}, y={}, wx={wx}, wy={wy}",
                            float(x),
                            float(y)
                        ));
                        repair_list.push((id, actual_wx, actual_wy));
                    }
                } else {
                    log.push(format!(
                        "vehicle {id} has non-finite coordinates x={}, y={}",
                        float(x),
                        float(y)
                    ));
                }
            }
        }
        if !repair_list.is_empty() {
            let tx = self.conn.transaction()?;
            {
                let mut update = tx.prepare("UPDATE vehicles SET wx=?, wy=? WHERE id=?")?;
                for (id, wx, wy) in repair_list {
                    update.execute([wx, wy, id])?;
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.updateVehicle: `isInDB`, then `updateDB` or `addToDB`, each committed.
    pub fn update_vehicle(&self, v: &VehicleBuffer) -> Result<(), String> {
        let write = || -> rusqlite::Result<()> {
            let in_db = self
                .conn
                .prepare_cached("SELECT 1 FROM vehicles WHERE id=?")?
                .exists([v.id])?;
            let sql = if in_db {
                "UPDATE vehicles SET wx = ?, wy = ?, x = ?, y = ?, worldversion = ?, inMeta = ?, data = ? WHERE id=?"
            } else {
                "INSERT INTO vehicles(wx,wy,x,y,worldversion,inMeta,data,id) VALUES(?,?,?,?,?,?,?,?)"
            };
            let (x, y) = (f64::from(v.x), f64::from(v.y));
            self.conn.prepare_cached(sql)?.execute(rusqlite::params![
                v.wx,
                v.wy,
                x,
                y,
                v.world_version,
                v.in_meta,
                v.bb,
                v.id
            ])?;
            Ok(())
        };
        write().map_err(|e| format!("java.sql.SQLException: {e}"))
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.removeVehicle
    pub fn remove_vehicle(&self, id: i32) -> Result<(), String> {
        if id < 1 {
            return Ok(());
        }
        self.conn
            .execute("DELETE FROM vehicles WHERE id=?", [id])
            .map(|_| ())
            .map_err(|e| format!("java.sql.SQLException: {e}"))
    }

    /// The ids of every row (`initUsedIDs`).
    pub fn used_ids(&self) -> Result<BTreeSet<i32>, String> {
        let mut ids = BTreeSet::new();
        self.init_used_ids(&mut ids, &mut BTreeSet::new())
            .map_err(|e| format!("java.sql.SQLException: {e}"))?;
        Ok(ids)
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.initUsedIDs: every row's chunk (`wy << 16 | wx`) and id.
    fn init_used_ids(
        &self,
        used_ids: &mut BTreeSet<i32>,
        seen_chunks: &mut BTreeSet<i32>,
    ) -> rusqlite::Result<()> {
        let mut st = self
            .conn
            .prepare("SELECT CAST(wx AS INTEGER), CAST(wy AS INTEGER), id FROM vehicles")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let wx = r.get::<_, Option<i64>>(0)?.unwrap_or(0) as i32;
            let wy = r.get::<_, Option<i64>>(1)?.unwrap_or(0) as i32;
            seen_chunks.insert(wy << 16 | wx);
            used_ids.insert(r.get::<_, i64>(2)? as i32);
        }
        Ok(())
    }

    /// Opens `vehicles.db` read-only, for a reader that is not the game's own store.
    pub fn open(db: &std::path::Path) -> Result<Self, String> {
        let conn = rusqlite::Connection::open_with_flags(
            db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("{}: {e}", db.display()))?;
        Ok(SqlStore { conn })
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.loadChunk (int, int, consumer): the rows of chunk (wx, wy) in the order
    /// SQLite returns them, keeping those whose first byte (serialise) is set and whose class id is a vehicle's.
    pub fn load_chunk(&self, wx: i32, wy: i32) -> Result<Vec<VehicleBuffer>, String> {
        self.rows("wx=? AND wy=?", &[wx, wy])
    }

    /// `load_chunk` of every chunk
    pub fn load_all(&self) -> Result<HashMap<(i32, i32), Vec<VehicleBuffer>>, String> {
        let mut out: HashMap<_, Vec<_>> = HashMap::new();
        for v in self.rows("1 ORDER BY id", &[])? {
            out.entry((v.wx, v.wy)).or_default().push(v);
        }
        Ok(out)
    }

    fn rows(&self, which: &str, of: &[i32]) -> Result<Vec<VehicleBuffer>, String> {
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT id, x, y, data, worldversion, inMeta, wx, wy FROM vehicles WHERE {which}"
            ))
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(rusqlite::params_from_iter(of), |r| {
                Ok(VehicleBuffer {
                    id: r.get(0)?,
                    wx: r.get(6)?,
                    wy: r.get(7)?,
                    // ResultSet.getFloat of a REAL column
                    x: r.get::<_, f64>(1)? as f32,
                    y: r.get::<_, f64>(2)? as f32,
                    bb: r.get(3)?,
                    world_version: r.get(4)?,
                    // ResultSet.getBoolean: NULL is false
                    in_meta: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let v = row.map_err(|e| e.to_string())?;
            let serialise = v.bb.first().is_some_and(|&s| s != 0);
            let class_id = v.bb.get(1).map(|&c| c as i8);
            let finite = v.x.is_finite() && v.y.is_finite();
            if finite && class_id == Some(FACTORY_VEHICLE_CLASS_ID) && serialise {
                out.push(v);
            }
        }
        Ok(out)
    }

    /// zombie.vehicles.VehiclesDB2.SQLStore.loadChunk (IsoChunk, consumer): the rows of the chunk in the order SQLite
    /// returns them; a row whose serialise byte is set and whose class id is a vehicle's goes to the consumer
    /// (`WorldStreamerThread.vehicleLoaded`, see `VehiclesDb2::load_chunk`). Every exception in the loop is caught,
    /// logged and ends the loop: NULL data (`getBinaryStream` null, `input.read` throws), data shorter than the two
    /// bytes read, an SQL error. Returns the rows taken before that and the exception's text.
    fn load_chunk_rows(&self, wx: i32, wy: i32) -> (Vec<VehicleBuffer>, Option<String>) {
        let mut out = Vec::new();
        let mut st = match self.conn.prepare(
            "SELECT id, x, y, data, worldversion, inMeta FROM vehicles WHERE wx=? AND wy=?",
        ) {
            Ok(st) => st,
            Err(e) => return (out, Some(format!("java.sql.SQLException: {e}"))),
        };
        let mut rows = match st.query([wx, wy]) {
            Ok(rows) => rows,
            Err(e) => return (out, Some(format!("java.sql.SQLException: {e}"))),
        };
        loop {
            let r = match rows.next() {
                Ok(Some(r)) => r,
                Ok(None) => return (out, None),
                Err(e) => return (out, Some(format!("java.sql.SQLException: {e}"))),
            };
            let row = (|| -> rusqlite::Result<_> {
                Ok((
                    r.get::<_, i32>(0)?,
                    // ResultSet.getFloat of a REAL column (NULL is 0)
                    r.get::<_, Option<f64>>(1)?.unwrap_or(0.0) as f32,
                    r.get::<_, Option<f64>>(2)?.unwrap_or(0.0) as f32,
                    r.get::<_, Option<Vec<u8>>>(3)?,
                    // ResultSet.getInt / getBoolean: NULL is 0 / false
                    r.get::<_, Option<i32>>(4)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                ))
            })();
            let (id, x, y, data, world_version, in_meta) = match row {
                Ok(row) => row,
                Err(e) => return (out, Some(format!("java.sql.SQLException: {e}"))),
            };
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            // getBinaryStream of NULL is null: setBytes(InputStream) calls read on it
            let Some(bb) = data else {
                return (out, Some("java.lang.NullPointerException".into()));
            };
            // bb.get() twice: the serialise flag, the class id
            if bb.len() < 2 {
                return (out, Some("java.nio.BufferUnderflowException".into()));
            }
            let serialise = bb[0] != 0;
            let class_id = bb[1] as i8;
            if class_id == FACTORY_VEHICLE_CLASS_ID && serialise {
                out.push(VehicleBuffer {
                    id,
                    wx,
                    wy,
                    x,
                    y,
                    world_version,
                    in_meta,
                    bb,
                });
            }
        }
    }

    /// The chunks that hold vehicles, ordered (for dumps and for loading a region).
    pub fn chunks(&self) -> Result<Vec<(i32, i32)>, String> {
        let mut st = self
            .conn
            .prepare("SELECT DISTINCT wx, wy FROM vehicles ORDER BY wx, wy")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string())).collect()
    }

    /// Load all valid serialized vehicle rows within chunk rectangle `[wx0..=wx1, wy0..=wy1]`.
    pub fn load_rect(
        &self,
        wx0: i32,
        wy0: i32,
        wx1: i32,
        wy1: i32,
    ) -> Result<Vec<VehicleBuffer>, String> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id, wx, wy, x, y, data, worldversion, inMeta FROM vehicles \
                 WHERE wx BETWEEN ?1 AND ?2 AND wy BETWEEN ?3 AND ?4 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([wx0, wx1, wy0, wy1], |r| {
                Ok(VehicleBuffer {
                    id: r.get(0)?,
                    wx: r.get(1)?,
                    wy: r.get(2)?,
                    x: r.get::<_, f64>(3)? as f32,
                    y: r.get::<_, f64>(4)? as f32,
                    bb: r.get(5)?,
                    world_version: r.get(6)?,
                    in_meta: r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let v = row.map_err(|e| e.to_string())?;
            let serialise = v.bb.first().is_some_and(|&s| s != 0);
            let class_id = v.bb.get(1).map(|&c| c as i8);
            let finite = v.x.is_finite() && v.y.is_finite();
            if finite && class_id == Some(FACTORY_VEHICLE_CLASS_ID) && serialise {
                out.push(v);
            }
        }
        Ok(out)
    }
}

/// One vehicle `VehiclesDB2.WorldStreamerThread.vehicleLoaded` takes for a chunk, up to the cut: its row and the
/// chunk-local square it computes, `(int) (x - wx * 8)`, `(int) (y - wy * 8)` at level 0 (float arithmetic; the
/// square itself is `chunk.getGridSquare(square_x, square_y, 0)`, None when the chunk has none there).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleLoaded {
    pub buffer: VehicleBuffer,
    pub square_x: i32,
    pub square_y: i32,
}

/// What `VehiclesDB2.loadChunk` gave for one chunk: the vehicles in row order, and the exception SQLStore.loadChunk
/// caught and logged (ExceptionLogger.logException) if one ended its loop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehicleChunkLoad {
    pub loaded: Vec<VehicleLoaded>,
    pub exception: Option<String>,
}

/// zombie.vehicles.VehiclesDB2: the world-streamer side, `worldStreamer.store` (an SQLStore; `None` is its
/// `conn == null`: `SQLStore.init` never opened `vehicles.db`, as with Core.isNoSave), and MainThread's sets.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
pub struct VehiclesDb2 {
    pub store: Option<SqlStore>,
    /// `main.usedIds`: the sqlIds taken
    pub used_ids: BTreeSet<i32>,
    /// `main.seenChunks`: the chunks (`wy << 16 | wx`) with a stored vehicle
    pub seen_chunks: BTreeSet<i32>,
}

#[cfg(not(target_arch = "wasm32"))]
impl VehiclesDb2 {
    /// zombie.vehicles.VehiclesDB2.init, `worldStreamer.store.init(main.usedIds, main.seenChunks)`
    /// (SQLStore.init): both sets cleared; unless Core.isNoSave (`dir` None), `create`, then the repair and the ids,
    /// an SQLException of either going to `log`. Err: the original exits the game (see `SqlStore::create`).
    pub fn init(dir: Option<&std::path::Path>, log: &mut Vec<String>) -> Result<Self, String> {
        let mut db = VehiclesDb2::default();
        if let Some(dir) = dir {
            let mut store = SqlStore::create(dir, log)?;
            let r = store
                .repair_stored_vehicle_chunks(log)
                .and_then(|()| store.init_used_ids(&mut db.used_ids, &mut db.seen_chunks));
            if let Err(e) = r {
                log.push(format!("java.sql.SQLException: {e}"));
            }
            db.store = Some(store);
        }
        Ok(db)
    }

    /// zombie.vehicles.VehiclesDB2.loadChunk(IsoChunk) on the World Streamer thread: WorldStreamerThread.loadChunk →
    /// SQLStore.loadChunk(chunk, this::vehicleLoaded) (nothing without a connection or a chunk). For each row taken,
    /// vehicleLoaded computes the square; the port stops there. NOT PORTED (the caller's part, in order, per vehicle):
    /// `chunk.getGridSquare(square_x, square_y, 0)`, `new BaseVehicle(IsoWorld.instance.currentCell)`,
    /// `setSquare(sq)`, `setCurrent(sq)`, `load(bb, worldVersion)` from byte 2 (`VehicleBuffer::load_vehicle`; on an
    /// exception the original logs "vehicle %d is being deleted because an error occurred loading it" and deletes the
    /// row: `store.removeVehicle(id)`), `sqlId = id`, `vehicle.chunk = chunk`, `softReset()` for a SoftReset job, and
    /// `chunk.vehicles.add(vehicle)`. An exception out of vehicleLoaded would end the row loop like the ones above.
    pub fn load_chunk(&self, chunk: Option<&IsoChunk>) -> VehicleChunkLoad {
        let (Some(store), Some(chunk)) = (&self.store, chunk) else {
            return VehicleChunkLoad::default();
        };
        let (rows, exception) = store.load_chunk_rows(chunk.wx, chunk.wy);
        let loaded = rows
            .into_iter()
            .map(|buffer| {
                let square_x = (buffer.x - chunk.wx.wrapping_mul(8) as f32) as i32;
                let square_y = (buffer.y - chunk.wy.wrapping_mul(8) as f32) as i32;
                VehicleLoaded {
                    buffer,
                    square_x,
                    square_y,
                }
            })
            .collect();
        VehicleChunkLoad { loaded, exception }
    }
}
