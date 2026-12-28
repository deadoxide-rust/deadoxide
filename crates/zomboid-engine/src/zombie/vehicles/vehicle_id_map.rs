//! zombie.vehicles.VehicleIDMap: the short ids of the vehicles in the world. `idToVehicle` holds the vehicles' presence
//! only (the port's vehicles are handles kept elsewhere).

/// zombie.vehicles.VehicleIDMap.MAX_IDS
const MAX_IDS: usize = 32767;
/// zombie.vehicles.VehicleIDMap.RESIZE_COUNT
const RESIZE_COUNT: usize = 256;

/// zombie.vehicles.VehicleIDMap
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VehicleIdMap {
    capacity: usize,
    id_to_vehicle: Vec<bool>,
    /// `freeId[0..freeIdSize]`
    free_id: Vec<i16>,
    warn_count: i32,
}

impl Default for VehicleIdMap {
    fn default() -> Self {
        VehicleIdMap {
            capacity: RESIZE_COUNT,
            id_to_vehicle: vec![false; RESIZE_COUNT],
            free_id: (0..RESIZE_COUNT as i16).collect(),
            warn_count: 0,
        }
    }
}

fn illegal(message: String) -> String {
    format!("java.lang.IllegalArgumentException: {message}")
}

impl VehicleIdMap {
    /// zombie.vehicles.VehicleIDMap.put (not on a client, which grows the map for the server's ids)
    pub fn put(&mut self, id: i16) -> Result<(), String> {
        match self.id_to_vehicle.get_mut(id as usize) {
            Some(v) if id >= 0 => {
                if *v {
                    return Err(illegal(format!("duplicate vehicle with id {id}")));
                }
                *v = true;
                Ok(())
            }
            _ => Err(illegal(format!(
                "invalid vehicle id {id} max={}",
                self.capacity
            ))),
        }
    }

    /// zombie.vehicles.VehicleIDMap.remove (not on a client: the id is free again)
    pub fn remove(&mut self, id: i16) -> Result<(), String> {
        match self.id_to_vehicle.get_mut(id as usize) {
            Some(v) if id >= 0 => {
                if !*v {
                    return Err(illegal(format!("no vehicle with id {id}")));
                }
                *v = false;
                self.free_id.push(id);
                Ok(())
            }
            _ => Err(illegal(format!(
                "invalid vehicle id={id} max={}",
                self.capacity
            ))),
        }
    }

    /// zombie.vehicles.VehicleIDMap.containsKey
    pub fn contains_key(&self, id: i16) -> bool {
        id >= 0 && self.id_to_vehicle.get(id as usize) == Some(&true)
    }

    /// zombie.vehicles.VehicleIDMap.Reset: every id up to the present capacity is free, the highest goes first.
    pub fn reset(&mut self) {
        self.id_to_vehicle.fill(false);
        self.free_id.clear();
        self.free_id.extend((0..self.capacity).map(|i| i as i16));
    }

    /// zombie.vehicles.VehicleIDMap.allocateID (not on a client): the last free id; -1 when all 32767 are in use, with
    /// the original's warning in `log` the first 100 times.
    pub fn allocate_id(&mut self, log: &mut Vec<String>) -> i16 {
        loop {
            if let Some(id) = self.free_id.pop() {
                return id;
            }
            if self.capacity >= MAX_IDS {
                if self.warn_count < 100 {
                    log.push("warning: ran out of unique vehicle ids".into());
                    self.warn_count += 1;
                }
                return -1;
            }
            self.resize(self.capacity + RESIZE_COUNT);
        }
    }

    /// zombie.vehicles.VehicleIDMap.resize
    fn resize(&mut self, capacity: usize) {
        let old_capacity = self.capacity;
        self.capacity = capacity.min(MAX_IDS);
        self.id_to_vehicle.resize(self.capacity, false);
        self.free_id
            .extend((old_capacity..self.capacity).map(|i| i as i16));
    }
}
