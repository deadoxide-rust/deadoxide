//! What a vehicle's containers hold when it comes into the world: zombie.vehicles.BaseVehicle.randomizeContainers.
use super::*;

/// A vehicle the session made, for the thread that has the loot tables.
#[derive(Clone, Debug, Default)]
pub struct VehicleLoot {
    /// `scriptType`; with the skin's number too it is a key of `VehicleDistributions`
    pub script_type: String,
    pub skin: i32,
    pub special_loot_chance: i32,
    /// `specificDistributionId`
    pub specific: Option<String>,
    /// Not a vehicle but a bag, the one of `containers`, to be rolled so many times
    pub bag: Option<i32>,
    /// Nor a vehicle: containers of a building, filled from this list of `ItemPickerJava.rooms`
    pub list: Option<String>,
    pub at: (i32, i32, i32),
    /// The containers that are not explored: the part's place in the vehicle, the container's type and capacity
    pub containers: Vec<(usize, String, i32)>,
}

/// The containers that were filled, as a save holds them.
pub type FilledContainers = Vec<(usize, Vec<u8>)>;

impl NewChunkLoot {
    /// zombie.vehicles.BaseVehicle.randomizeContainers; for a bag, ItemPickerJava.rollContainerItem.
    pub(crate) fn fill_vehicle(
        &mut self,
        v: &VehicleLoot,
        scripts: &Scripts<'_>,
        clock: &GameTime,
        rand: &mut RandAbstract<java::Random>,
    ) -> Result<FilledContainers> {
        let picker = &self.tables.picker;
        let all = &picker.vehicle_distributions;
        let of_skin = all.get(&format!("{}{}", v.script_type, v.skin));
        let do_specific = of_skin.is_none();
        let distribution = of_skin.or_else(|| all.get(&v.script_type));
        let list = v.list.as_ref().and_then(|l| picker.rooms.get(l));
        let known = match v.bag {
            _ if v.list.is_some() => list.is_some_and(|l| {
                let mut all = v.containers.iter();
                all.all(|(_, t, _)| l.containers.contains_key(t))
            }),
            // `ItemPickerJava.containers` has the items' short types
            Some(_) => v.containers.iter().all(|(_, t, _)| {
                let short = t.split_once('.').map_or(t.as_str(), |(_, t)| t);
                picker.containers.contains_key(short)
            }),
            None => distribution.is_some(),
        };
        if !known {
            return Ok(Vec::new());
        }
        let mut draws = std::mem::replace(rand, RandAbstract::new(java::Random::new(0)));
        let room = distribution.and_then(|distribution| {
            let specific = &distribution.specific;
            let room = if do_specific
                && draws.next(100) <= v.special_loot_chance
                && !specific.is_empty()
            {
                // PZArrayUtil.pickRandom
                specific.get(draws.next(specific.len() as i32) as usize)
            } else {
                distribution.normal.as_ref()
            };
            let own = v.specific.as_deref().filter(|id| !id.trim().is_empty());
            own.and_then(|id| {
                let mut all = specific.iter();
                all.find(|r| r.specific_id.as_deref() == Some(id))
            })
            .or(room)
        });
        let room = list.or(room);
        let mut roller = LootRoller::new(
            &self.tables.startup,
            &self.tables.picker,
            &self.sandbox,
            &self.stash,
            draws,
        );
        roller.game_time = clock.clone();
        roller.world = std::mem::take(&mut self.world);
        roller.moveables_instanced = std::mem::take(&mut self.moveables_instanced);
        let (x, y, z) = v.at;
        let mut result = Ok(());
        let mut rolled = Vec::new();
        for (part, r#type, capacity) in &v.containers {
            let square = LootSquare {
                x,
                y,
                z,
                room: None,
            };
            let mut c = LootContainer::new(r#type, *capacity, Some(square));
            if let Some(times) = v.bag {
                match roller.roll_container_item(r#type, square, times) {
                    Ok(inner) => c = inner,
                    Err(e) => result = Err(e),
                }
            } else if roller.rand.next(100) <= 100 {
                result = roller.fill_container_type(room, &mut c, "");
            }
            rolled.push((*part, c));
            if result.is_err() {
                break;
            }
        }
        self.world = std::mem::take(&mut roller.world);
        self.moveables_instanced = std::mem::take(&mut roller.moveables_instanced);
        *rand = roller.rand;
        result.map_err(|e| anyhow!("the loot of a vehicle: {e}"))?;

        let mut live = World::new(scripts, self.sandbox.clone(), 1.0, 0);
        live.game_time = clock.clone();
        let mut out = Vec::new();
        for (part, c) in rolled {
            let (raw, skipped) = container_bytes(&mut live, &c).map_err(|e| anyhow!(e))?;
            for (item, why) in skipped {
                self.skipped.entry(item).or_insert((0, why)).0 += 1;
            }
            out.push((part, raw));
        }
        Ok(out)
    }
}
