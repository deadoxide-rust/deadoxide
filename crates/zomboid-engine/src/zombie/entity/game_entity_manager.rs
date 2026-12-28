//! zombie.entity.GameEntityManager with its Engine, SystemManager and MetaEntitySystem: the systems of a world and the
//! entities that go on without their square ("meta" entities, `entity_data.bin`). NOT PORTED: what the systems do each
//! tick (crafting, drying, fluids), the entities of loaded squares, and the components' own state: a meta entity keeps
//! the bytes of its components and is saved with them.
use crate::java_nio::{ByteBlock, ByteBuffer, ByteBufferWriter};

/// zombie.entity.EngineSystem, the fields that give its place in the lists of SystemManager.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineSystem {
    pub name: &'static str,
    pub updater: bool,
    pub simulation_updater: bool,
    pub update_priority: i32,
    pub renderer: bool,
    pub render_last_priority: i32,
}

/// `super(updater, simulationUpdater, updatePriority)` of a system.
const fn updating(
    name: &'static str,
    updater: bool,
    simulation_updater: bool,
    update_priority: i32,
) -> EngineSystem {
    EngineSystem {
        name,
        updater,
        simulation_updater,
        update_priority,
        renderer: false,
        render_last_priority: i32::MAX,
    }
}

/// The systems GameEntityManager.Init adds, in its order.
pub const SYSTEMS: [EngineSystem; 10] = [
    updating("CraftLogicSystem", false, true, 4),
    updating("UsingPlayerUpdateSystem", true, false, 0),
    updating("InventoryItemSystem", true, false, 1),
    updating("MetaEntitySystem", false, false, i32::MAX),
    updating("LogisticsSystem", false, true, 3),
    updating("ResourceUpdateSystem", false, true, 8),
    updating("MashingLogicSystem", true, false, 6),
    updating("FurnaceLogicSystem", false, true, 5),
    updating("FluidContainerUpdateSystem", false, true, 2),
    EngineSystem {
        renderer: true,
        render_last_priority: 0,
        ..updating("RenderLastSystem", false, false, i32::MAX)
    },
];

/// zombie.entity.MetaEntity: an object's entity while its square is not loaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetaEntity {
    pub entity_net_id: i64,
    pub original_entity_type: i8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub is_outside_cached: bool,
    /// (ComponentType id, what the component saved)
    pub components: Vec<(i16, Vec<u8>)>,
}

/// The ids of ComponentType that make a component (`Undefined` and the holes in the numbers do not).
fn makes_component(id: i16) -> bool {
    matches!(id, 1..=3 | 6..=9 | 11..=26)
}

impl MetaEntity {
    /// zombie.entity.MetaEntity.loadMetaEntity
    fn load(b: &mut ByteBuffer, world_version: i32) -> Result<Self, String> {
        let mut e = MetaEntity {
            entity_net_id: b.get_long()?,
            original_entity_type: b.get()?,
            x: b.get_float()?,
            y: b.get_float()?,
            z: b.get_float()?,
            ..Default::default()
        };
        if world_version >= 233 {
            e.is_outside_cached = b.get()? == 1;
        }
        // GameEntity.loadEntity
        let count = b.get()?;
        for _ in 0..count.max(0) {
            let block = ByteBlock::start(b)?;
            let start = b.position();
            let id = b.get_short()?;
            block.skip_and_end(b)?;
            // an id without a component: the exception is logged and its block skipped
            if !makes_component(id) {
                continue;
            }
            let data = (b.array().get(start + 2..b.position()))
                .unwrap_or(&[])
                .to_vec();
            // a type the entity already has loads over it
            match e.components.iter_mut().find(|c| c.0 == id) {
                Some(c) => c.1 = data,
                None => e.components.push((id, data)),
            }
        }
        Ok(e)
    }

    /// zombie.entity.MetaEntity.saveMetaEntity
    fn save(&self, w: &mut ByteBufferWriter) {
        w.put_long(self.entity_net_id);
        w.put(self.original_entity_type);
        w.put_float(self.x);
        w.put_float(self.y);
        w.put_float(self.z);
        w.put(i8::from(self.is_outside_cached));
        // GameEntity.saveEntity; addComponent stops at 127
        w.put(self.components.len() as i8);
        for (id, data) in &self.components {
            w.put_int(2 + data.len() as i32);
            w.put_short(*id);
            w.put_bytes(data);
        }
    }

    /// GameEntityManager.RegisterEntity's first checks: a component other than Script.
    fn registers(&self) -> bool {
        self.components.iter().any(|c| c.0 != 9)
    }
}

/// zombie.entity.GameEntityManager
#[derive(Debug, Default)]
pub struct GameEntityManager {
    /// SystemManager's systems, in the order they were added; empty while there is no engine
    pub systems: Vec<EngineSystem>,
    pub updater_systems: Vec<EngineSystem>,
    pub simulation_updater_systems: Vec<EngineSystem>,
    pub renderer_systems: Vec<EngineSystem>,
    /// The bucket "MetaEntities"; the ids are idToEntityMap's
    pub meta_entities: Vec<MetaEntity>,
}

impl GameEntityManager {
    /// zombie.entity.GameEntityManager.Init: a new engine, then the save's `entity_data.bin` (None: no file). `Err` is
    /// the exception the original logs; the entities read before it stay.
    pub fn init(&mut self, data: Option<&[u8]>, world_version: i32) -> Result<(), String> {
        // `Reset` empties idToEntityMap, so a new engine starts without entities
        *self = Self::default();
        for system in SYSTEMS {
            self.add_system(system);
        }
        match data {
            Some(data) => self.load_meta_entities(data, world_version),
            None => Ok(()),
        }
    }

    /// zombie.entity.SystemManager.addSystemInternal and updateSystemMembership
    fn add_system(&mut self, system: EngineSystem) {
        self.systems.push(system);
        if system.updater {
            self.updater_systems.push(system);
        }
        if system.simulation_updater {
            self.simulation_updater_systems.push(system);
        }
        if system.renderer {
            self.renderer_systems.push(system);
        }
        self.updater_systems.sort_by_key(|s| s.update_priority);
        (self.simulation_updater_systems).sort_by_key(|s| s.update_priority);
        (self.renderer_systems).sort_by_key(|s| s.render_last_priority);
    }

    /// zombie.entity.MetaEntitySystem.loadMetaEntities
    fn load_meta_entities(&mut self, data: &[u8], world_version: i32) -> Result<(), String> {
        let mut b = ByteBuffer::wrap(data);
        for _ in 0..b.get_int()? {
            let entity = MetaEntity::load(&mut b, world_version)?;
            // RegisterEntity
            if entity.registers() && self.get_entity(entity.entity_net_id).is_none() {
                self.meta_entities.push(entity);
            }
        }
        Ok(())
    }

    /// zombie.entity.GameEntityManager.GetEntity, of the meta entities
    pub fn get_entity(&self, id: i64) -> Option<&MetaEntity> {
        self.meta_entities.iter().find(|e| e.entity_net_id == id)
    }

    /// zombie.entity.GameEntityManager.Save (MetaEntitySystem.saveMetaEntities): the bytes of `entity_data.bin`.
    pub fn save(&self) -> Vec<u8> {
        let mut w = ByteBufferWriter::new();
        w.put_int(self.meta_entities.len() as i32);
        for entity in &self.meta_entities {
            entity.save(&mut w);
        }
        w.bytes().to_vec()
    }

    /// zombie.entity.GameEntityManager.Reset
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
