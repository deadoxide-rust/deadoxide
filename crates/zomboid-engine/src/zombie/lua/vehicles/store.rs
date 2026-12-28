//! What the running game writes into `vehicles.db`: zombie.vehicles.VehiclesDB2's MainThread (the ids, the bytes made
//! here) and its WorldStreamerThread (the rows, written by a thread of their own so that no frame waits for the disk).
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::thread::JoinHandle;

use super::vehicle::{Chr, VehicleObject};
use super::Cx;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::lua::exposed_doors::as_player;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::with_factory;
use crate::zombie::vehicles::base_vehicle as saved;
use crate::zombie::vehicles::vehicles_db2::{SqlStore, VehicleBuffer};

enum Write {
    Update(Box<VehicleBuffer>),
    Remove(i32),
}

pub struct VehicleStore {
    /// None: the save is not written (`Core.isNoSave`)
    queue: Option<Sender<Write>>,
    /// What the thread could not write, once the queue is closed
    thread: Option<JoinHandle<Vec<String>>>,
    /// `main.usedIds`
    used: BTreeSet<i32>,
}

impl VehicleStore {
    /// `writes`: the game writes its save
    pub fn new(save: &Path, writes: bool, log: &mut Vec<String>) -> Self {
        let mut store = VehicleStore {
            queue: None,
            thread: None,
            used: BTreeSet::new(),
        };
        if !writes {
            // the ids stay apart from the rows' all the same
            let file = save.join("vehicles.db");
            if file.exists() {
                match SqlStore::open(&file).and_then(|db| db.used_ids()) {
                    Ok(ids) => store.used = ids,
                    Err(e) => log.push(format!("VehiclesDB2: {e}")),
                }
            }
            return store;
        }
        let db = SqlStore::create(save, log).and_then(|db| Ok((db.used_ids()?, db)));
        match db {
            Ok((ids, db)) => {
                let (queue, rows) = channel();
                store.used = ids;
                store.queue = Some(queue);
                store.thread = Some(std::thread::spawn(move || {
                    let mut failed = Vec::new();
                    for w in rows {
                        let done = match w {
                            Write::Update(v) => db.update_vehicle(&v),
                            Write::Remove(id) => db.remove_vehicle(id),
                        };
                        failed.extend(done.err());
                    }
                    failed
                }));
            }
            Err(e) => log.push(format!("the vehicles are not saved: {e}")),
        }
        store
    }

    /// zombie.vehicles.VehiclesDB2.MainThread.allocateID
    pub fn allocate_id(&mut self) -> i32 {
        let free = (1..i32::MAX).find(|i| !self.used.contains(i));
        // "ran out of unused vehicle ids" would be an exception; there is no room for that many rows
        let id = free.unwrap_or(-1);
        self.used.insert(id);
        id
    }

    /// zombie.vehicles.VehiclesDB2.MainThread.addVehicle and updateVehicle
    pub fn update(&mut self, cx: &mut Cx, v: &VehicleObject) -> Result<(), Fail> {
        if v.sql_id.get() == -1 {
            v.sql_id.set(self.allocate_id());
        }
        if self.queue.is_none() {
            return Ok(());
        }
        let in_meta = v.should_update_in_meta(cx)?;
        let data = v.to_saved()?;
        self.write(cx, v.sql_id.get(), &data, in_meta)
    }

    fn write(
        &self,
        cx: &Cx,
        id: i32,
        data: &saved::BaseVehicle,
        in_meta: bool,
    ) -> Result<(), Fail> {
        let mut not_written = Vec::new();
        let row = with_factory(cx.s, |f| {
            VehicleBuffer::of(id, data, in_meta, f, &mut not_written)
        });
        let mut log = cx.world().log.borrow_mut();
        log.extend(not_written.iter().map(|e| format!("vehicle {id}: {e}")));
        drop(log);
        if let Some(q) = &self.queue {
            // a thread that is gone has said why in what `close` gives
            let _ = q.send(Write::Update(Box::new(row?)));
        }
        Ok(())
    }

    /// zombie.vehicles.VehiclesDB2.removeVehicle. The original keeps the id in `usedIds`.
    pub fn remove(&self, id: i32) {
        if let Some(q) = &self.queue {
            let _ = q.send(Write::Remove(id));
        }
    }

    /// Waits for the rows still to be written.
    pub fn close(&mut self) -> Vec<String> {
        self.queue = None;
        let ended = self.thread.take().map(JoinHandle::join);
        match ended {
            Some(Ok(failed)) => failed,
            Some(Err(_)) => vec!["the thread that writes vehicles.db panicked".into()],
            None => Vec::new(),
        }
    }
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.shouldUpdateInMeta
    pub fn should_update_in_meta(&self, cx: &mut Cx) -> Result<bool, Fail> {
        // isSirenActive: hasSiren, a mode, battery
        Ok(self.is_alarm_active(cx)?
            || (self.script().is_some_and(|s| s.lightbar.enable)
                && self.lightbar_siren_mode.get() > 0
                && self.get_battery_charge(cx)? > 0.0)
            || self.is_engine_running())
    }
}

/// zombie.iso.IsoCell.putInVehicle: a player who was saved in a vehicle sits in it again. Whether the search is over: the
/// chunks around the player are here (the original has them all when the game starts).
pub fn put_in_vehicle(cx: &mut Cx, chr: &Chr) -> Result<bool, Fail> {
    let (at, saved) = {
        let p = as_player(chr)?;
        let p = p.player.borrow();
        let m = &p.character.moving;
        ([m.x, m.y, m.z], p.saved_vehicle)
    };
    let Some(saved) = saved.filter(|s| s.seat != -1) else {
        return Ok(true);
    };
    let [x, y, z] = at.map(fastfloor);
    let all: Vec<Rc<VehicleObject>> = cx.world().vehicles.borrow().clone();
    let new: Vec<Rc<VehicleObject>> = cx.world().add_vehicles.borrow().clone();
    let mut here = true;
    for wy in (y - 4) / 8..=(y + 4) / 8 {
        for wx in (x - 4) / 8..=(x + 4) / 8 {
            if !cx.world().chunks.borrow().contains(&(wx, wy)) {
                here = false;
                continue;
            }
            for v in all.iter().chain(&new) {
                if v.chunk.get() != Some((wx, wy)) {
                    continue;
                }
                let (vx, vy, vz) = v.xyz();
                let (dx, dy) = (vx - saved.x, vy - saved.y);
                if fastfloor(vz) != z || dx * dx + dy * dy >= 0.010000001 {
                    continue;
                }
                if v.vehicle_id.get() == -1 {
                    return Ok(true);
                }
                let seat = i32::from(saved.seat);
                let position = v.get_passenger_position(seat, "inside");
                if let Some(position) = position {
                    if !v.is_seat_occupied(cx, seat)? {
                        v.enter_at(cx, seat, Some(chr), position.offset)?;
                        cx.trigger("OnEnterVehicle", &[Object::Userdata(chr.clone())])?;
                        let sits = v.get_character(seat).is_some_and(|c| Rc::ptr_eq(&c, chr));
                        if sits && saved.running {
                            v.resume_running_after_load(cx)?;
                        }
                    }
                }
                return Ok(true);
            }
        }
    }
    Ok(here)
}
