//! The vehicles of the running game as the objects Lua holds: zombie.vehicles.BaseVehicle, its parts and engine, and
//! the vehicle part of zombie.iso.IsoCell (`vehicles`, `addVehicles`), zombie.vehicles.VehicleIDMap and
//! zombie.core.physics.WorldSimulation.
mod basic_building;
mod boarded_stories;
pub mod car_controller;
mod dead_survivor_stories;
pub mod device;
pub mod draw;
pub mod engine;
pub mod exposed;
pub mod exposed_part;
pub mod exposed_player;
pub mod extra;
pub mod fences_bent;
mod fixed_stories;
pub mod geometry;
pub mod host;
pub mod keys;
pub mod lights;
pub mod list_loot;
pub mod object_hits;
pub mod part;
pub mod path;
pub mod pedestrians;
pub(crate) mod place_stories;
mod player;
pub mod script_object;
pub(in crate::zombie::lua) mod smash;
pub mod sounds;
pub mod stats;
mod store;
pub mod story_host;
mod swat_stories;
mod table_stories;
pub mod towing;
mod trashed_stories;
pub mod update;
pub mod vehicle;
pub mod world_simulation;
mod zone_story_host;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use super::exposed_doors::as_player;
use super::exposed_methods::{hash, npe, sandbox_options_instance};
use super::exposer::{Fail, JavaStatics};
use super::item_place::{loose_item, not_ported};
use super::new_game_player::{client, shared};
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::characters::iso_zombie_ragdoll::RagdollContact;
use crate::zombie::characters::iso_zombie_vehicle::VehicleHit;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::sandbox_options::Value;
use crate::zombie::scripting::objects::vehicle_script::VehicleScript;
use crate::zombie::vehicles::vehicle_engine_rpm::VehicleEngineRPM;
use crate::zombie::vehicles::vehicle_id_map::VehicleIdMap;
use crate::zombie::vehicles::vehicle_type::{VehicleType, VehicleTypes};
use car_controller::DrivingKeys;
use part::Item;
use vehicle::{Chr, VehicleObject};

/// What the vehicles read of one loaded square.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundSquare {
    pub has_floor: bool,
    /// The sprite name of `getFloor()`
    pub floor: Option<String>,
    /// The room's name contains "garagestorage"
    pub garage: bool,
    pub in_room: bool,
    /// The room's name
    pub room: Option<String>,
    pub solid: bool,
    pub solid_trans: bool,
    pub tree: bool,
    /// isWaterSquare
    pub water: bool,
    pub outside: bool,
    /// `isFree(true)`
    pub free: bool,
}

/// `getNearestBuilding` of a point: its key and how many squares `getFreeSquareInRoom` picks from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearBuilding {
    pub key_id: i32,
    pub free_squares: i32,
}

/// What a vehicle that drives through an object of a square reads of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitObject {
    pub square: (i32, i32, i32),
    /// Its place in the square's objects, and its sprite: together its identity
    pub index: usize,
    pub sprite: Option<String>,
    /// `CarSlowFactor`
    pub car_slow_factor: Option<i32>,
    /// `HitByCar`, and `MinimumCarSpeedDmg` (150 without one)
    pub hit_by_car: bool,
    pub minimum_car_speed_dmg: i32,
    /// The square has collideN or collideW
    pub square_collides: bool,
    pub window: bool,
    /// IsoTree.getSize
    pub tree_size: Option<i32>,
    pub bush: bool,
    /// Its tileset is d_generic_1 or d_plants_1
    pub plant: bool,
}

impl HitObject {
    /// `getObjectX`, `getObjectY`
    pub fn center(&self) -> [f32; 2] {
        [self.square.0 as f32 + 0.5, self.square.1 as f32 + 0.5]
    }
    fn same(&self, o: &HitObject) -> bool {
        self.square == o.square && self.index == o.index && self.sprite == o.sprite
    }
}

/// A container of the map as the search for a key's hiding place looks at it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SquareContainer {
    /// The index of its object on the square
    pub index: usize,
    pub kind: String,
    pub looted: bool,
    /// The full types of its items, those inside its bags too
    pub items: Vec<String>,
}

/// The loaded world under the vehicles, given by the host that holds the chunks.
pub trait Ground {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<GroundSquare>;
    /// Whether `square` gives one
    fn has_square(&self, x: i32, y: i32, z: i32) -> bool {
        self.square(x, y, z).is_some()
    }
    /// `IsoGridSquare.getZoneType`
    fn zone_type(&self, x: i32, y: i32, z: i32) -> Option<String>;
    /// `IsoMetaGrid.getZonesAt(x, y, 0)`: the type and the name of each
    fn zones(&self, x: i32, y: i32) -> Vec<(String, Option<String>)>;
    /// `IsoMetaGrid.getVehicleZoneAt(x, y, z).name`
    fn vehicle_zone_name(&self, x: i32, y: i32, z: i32) -> Option<String>;
    fn nearest_building(&self, x: f32, y: f32) -> Option<NearBuilding>;
    /// `IsoMetaGrid.isValidChunk`
    fn is_valid_chunk(&self, wx: i32, wy: i32) -> bool;
    /// The objects of a square (IsoWorldInventoryObject left out), added to `out`
    fn hit_objects(&self, at: (i32, i32, i32), out: &mut Vec<HitObject>);
    /// `object.container` of the square's objects that have one, added to `out`
    fn containers(&self, at: (i32, i32, i32), out: &mut Vec<SquareContainer>);
    /// zombie.audio.parameters.ParameterVehicleRoadMaterial.getMaterial: its label
    fn road_material(&self, x: i32, y: i32, z: i32) -> f32;
    /// PolygonalMap2.lineClearCollide against the squares (true: blocked); flags 1 ignore doors, 2 close to walls
    fn line_clear_collide(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        z: i32,
        flags: i32,
    ) -> Result<bool, String>;
}

/// What the vehicle methods run on: the statics and the Lua thread of the session.
pub struct Cx<'a> {
    pub s: &'a Rc<JavaStatics>,
    pub t: &'a mut KahluaThread,
}

impl Cx<'_> {
    /// Rand (RandStandard)
    pub fn rand<R>(
        &mut self,
        f: impl FnOnce(&mut RandAbstract<CellularAutomatonRng>) -> R,
    ) -> Result<R, Fail> {
        let client = client(self.s)?;
        let r = f(&mut client.rand_standard.borrow_mut());
        Ok(r)
    }
    /// An integer or enum option of SandboxOptions.instance
    pub fn sandbox_int(&mut self, name: &str) -> Result<i32, Fail> {
        let o = sandbox_options_instance(self.s, self.t).map_err(Fail::Lua)?;
        let v = o.0.borrow().get_int(name);
        v.ok_or_else(npe)
    }
    pub fn sandbox_double(&mut self, name: &str) -> Result<f64, Fail> {
        let o = sandbox_options_instance(self.s, self.t).map_err(Fail::Lua)?;
        let o = o.0.borrow();
        match o.get(name) {
            Some(Value::Double(d)) => Ok(*d),
            _ => Err(npe()),
        }
    }
    pub fn sandbox_bool(&mut self, name: &str) -> Result<bool, Fail> {
        let o = sandbox_options_instance(self.s, self.t).map_err(Fail::Lua)?;
        let o = o.0.borrow();
        match o.get(name) {
            Some(Value::Boolean(b)) => Ok(*b),
            _ => Err(npe()),
        }
    }
    /// LuaEventManager.triggerEvent
    pub fn trigger(&mut self, event: &str, args: &[Object]) -> Result<(), Fail> {
        let env = self.s.env()?;
        let r = self.s.events.trigger_event(event, &env, self.t, args);
        r.map(|_| ()).map_err(Fail::Lua)
    }
    /// zombie.vehicles.BaseVehicle.callLuaVoid
    pub fn call_void(&mut self, function: &str, args: &[Object]) -> Result<(), Fail> {
        match super::container_items::function_object(self.s, function)? {
            Some(f) => super::exposed_ui::call_void(self.t, &f, args),
            None => Ok(()),
        }
    }
    /// zombie.vehicles.BaseVehicle.callLuaBoolean, `Boolean.TRUE.equals` of it
    pub fn call_true(&mut self, function: &str, args: &[Object]) -> Result<bool, Fail> {
        let Some(f) = super::container_items::function_object(self.s, function)? else {
            return Ok(false);
        };
        let r = self.t.pcall_args(&f, args).map_err(Fail::Lua)?;
        super::exposed_ui::report_failure(&r);
        // LuaCaller.protectedCallBoolean: null when the call failed or gave no boolean
        Ok(matches!(r.first(), Some(Object::Boolean(true)))
            && matches!(r.get(1), Some(Object::Boolean(true))))
    }
    /// ScriptManager.getVehicle: one object per script
    pub fn vehicle_script(&mut self, name: &str) -> Result<Option<Rc<VehicleScript>>, Fail> {
        let w = self.world();
        if let Some(s) = w.scripts.borrow().get(name) {
            return Ok(Some(s.clone()));
        }
        let client = client(self.s)?;
        let all = &shared(&client)?.scripts.vehicles;
        let Some(found) = crate::zombie::vehicles::vehicle_script_of(all, name) else {
            return Ok(None);
        };
        let full = found.get_full_name();
        let mut cache = w.scripts.borrow_mut();
        let one = cache.get(&full).cloned();
        let one = one.unwrap_or_else(|| Rc::new(found.clone()));
        cache.insert(full, one.clone());
        cache.insert(name.into(), one.clone());
        Ok(Some(one))
    }
    /// zombie.vehicles.BaseVehicle.getVehicleEngineRPM: an unknown type is an empty table
    pub fn engine_rpm(&mut self, script: &VehicleScript) -> Result<VehicleEngineRPM, Fail> {
        let client = client(self.s)?;
        let all = &shared(&client)?.scripts.vehicle_engine_rpms;
        let name = script.engine_rpm_type.as_str();
        let found = all.iter().find(|r| r.name.as_deref() == Some(name));
        Ok(found.cloned().unwrap_or_else(|| {
            let line = format!("unknown vehicleEngineRPM \"{name}\"");
            self.world().log.borrow_mut().push(line);
            VehicleEngineRPM::new(None)
        }))
    }
    pub fn ground(&self) -> Option<Rc<dyn Ground>> {
        self.world().ground.borrow().clone()
    }
    pub fn square(&self, x: i32, y: i32, z: i32) -> Option<GroundSquare> {
        self.ground()?.square(x, y, z)
    }
    pub fn zone_type(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ground()?.zone_type(x, y, z)
    }
    pub fn zones(&self, x: i32, y: i32) -> Vec<(String, Option<String>)> {
        self.ground().map_or_else(Vec::new, |g| g.zones(x, y))
    }
    pub fn vehicle_zone_name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ground()?.vehicle_zone_name(x, y, z)
    }
    /// IsoGameCharacter.getForwardDirection
    pub fn forward_direction(&self, chr: &Chr) -> Result<Vector2, Fail> {
        let p = as_player(chr)?;
        if let Some((x, y)) = p.walk.forward.get() {
            return Ok(Vector2::new(x, y));
        }
        let (x, y) = IsoDirections::from_index(p.player.borrow().character.moving.dir).to_vector();
        let mut v = Vector2::new(x, y);
        v.normalize();
        Ok(v)
    }
    /// PolygonalMap2.lineClearCollide(fromX, fromY, toX, toY, z, ignoreVehicle, ignoreDoors, closeToWalls): the
    /// squares, then the other vehicles. True: blocked.
    pub fn line_clear_collide(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        z: i32,
        ignore: &VehicleObject,
        ignore_doors: bool,
        close_to_walls: bool,
    ) -> Result<bool, Fail> {
        if let Some(g) = self.ground() {
            let flags = i32::from(ignore_doors) | (i32::from(close_to_walls) * 2);
            let blocked = g.line_clear_collide(from, to, z, flags);
            if blocked.map_err(|e| not_ported(&e))? {
                return Ok(true);
            }
        }
        let all = self.world().vehicles.borrow().clone();
        Ok(all
            .iter()
            .any(|v| !std::ptr::eq(&**v, ignore) && v.blocks_line(self, from, to, z)))
    }
    /// ClimateManager.getAirTemperatureForSquare(square)
    pub fn air_temperature(&self, (x, y, z): (i32, i32, i32)) -> Result<f32, Fail> {
        let in_room = self.square(x, y, z).is_some_and(|s| s.in_room);
        // shortcut: no grid power in the room, as the session's other readers; ask IsoWorld.isHydroPowerOn when it is
        super::exposed_game_time::with_climate(self.s, |c| {
            c.get_air_temperature_for_square(in_room, z, false, None, false)
        })
        .map_err(|e| not_ported(&e))
    }
    pub fn is_raining(&self) -> Result<bool, Fail> {
        super::exposed_game_time::with_climate(self.s, |c| c.is_raining())
            .map_err(|e| not_ported(&e))
    }
    /// IsoPlayer.isBlockMovement: no script of the session sets it (`setBlockMovement` is not exposed yet)
    pub fn is_block_movement(&self, _chr: &Chr) -> Result<bool, Fail> {
        Ok(false)
    }
    /// Core.getInstance().getOptionLeaveKeyInIgnition()
    pub fn leave_key_in_ignition(&self) -> bool {
        super::exposed_core::option_bool(self.s, "optionLeaveKeyInIgnition")
    }
    /// GameTime.getTimeDelta
    pub fn time_delta(&self) -> f32 {
        let (m, mut bias) = (self.multiplier(), 1.0);
        super::exposed_game_time::with_game_time(self.s, |g| bias = g.multiplier_bias);
        m / 0.8 / bias / 60.0
    }
    /// GameTime.getRealworldSecondsSinceLastUpdate
    pub fn real_seconds(&self) -> f32 {
        let mut fps = 1.0;
        super::exposed_game_time::with_game_time(self.s, |g| fps = g.fps_multiplier);
        0.016_666_668 * fps
    }
    /// PerformanceSettings.getLockFPS
    pub fn lock_fps(&self) -> i32 {
        self.s.state.performance_settings.borrow().lock_fps
    }
    /// `square.AddWorldInventoryItem(item, 0, 0, 0)`
    pub fn drop_item(&self, (x, y, z): (i32, i32, i32), item: &Item) -> Result<(), Fail> {
        let q = super::exposed_player::square_object(&self.s.state, x, y, z);
        super::floor_items::add_world_inventory_item(self.s, &q, item, (0.0, 0.0, 0.0))
    }
    /// InventoryItemFactory.CreateItem
    pub fn create_item(&mut self, item_type: &str) -> Result<Option<Item>, Fail> {
        let item = super::new_game_player::create_item(self.s, self.t, item_type)?;
        item.map(loose_item).transpose()
    }
    /// Whether the session's map has the chunks of the squares beside (x, y) too; those it has not are asked for.
    pub fn has_squares_around(&self, (x, y, _): (i32, i32, i32)) -> bool {
        let mut here = true;
        for (x, y) in [
            (x - 1, y - 1),
            (x + 1, y - 1),
            (x - 1, y + 1),
            (x + 1, y + 1),
        ] {
            let chunk = (x.div_euclid(8), y.div_euclid(8));
            // the edge of the scene: nothing will come
            let loaded = self.world().chunks.borrow().contains(&chunk);
            if loaded && !super::session_world::has_chunk(&self.s.state, chunk) {
                self.world().wanted_chunks.borrow_mut().insert(chunk);
                here = false;
            }
        }
        here
    }
    pub fn world(&self) -> &VehicleWorld {
        &self.s.state.vehicles
    }
    /// GameTime.getInstance().getWorldAgeHours()
    pub fn world_age_hours(&self) -> f64 {
        let mut hours = 0.0;
        super::exposed_game_time::with_game_time(self.s, |g| hours = g.get_world_age_hours());
        hours
    }
    /// GameTime.instance.getMultiplier(), with IsoPlayer.allPlayersAsleep of the one player
    pub fn multiplier(&self) -> f32 {
        let asleep = super::object_picker::with_player(self.s, |p| {
            let asleep = p.player.try_borrow().is_ok_and(|p| p.character.asleep);
            asleep && !super::ingame_time::is_dead(p)
        });
        let asleep = asleep.unwrap_or(false);
        let fps = self.lock_fps();
        let mut m = 1.6;
        super::exposed_game_time::with_game_time(self.s, |g| m = g.live_multiplier(asleep, fps));
        m
    }
}

/// WorldSoundManager.addSound of a vehicle, for the host's zombies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleWorldSound {
    pub at: [i32; 3],
    pub radius: i32,
    pub volume: i32,
}

/// The vehicles of `IsoWorld.instance.currentCell` and the statics around them.
#[derive(Default)]
pub struct VehicleWorld {
    /// IsoCell.vehicles
    pub vehicles: RefCell<Vec<Rc<VehicleObject>>>,
    /// IsoCell.addVehicles
    pub add_vehicles: RefCell<Vec<Rc<VehicleObject>>>,
    pub ids: RefCell<VehicleIdMap>,
    /// WorldSimulation.instance.offsetX, offsetY
    pub offset: Cell<[f32; 2]>,
    /// WorldSimulation.instance.created
    pub created: Cell<bool>,
    /// IsoPlayer.players[0].vehicle (the session has one character)
    pub player_vehicle: RefCell<Option<Rc<VehicleObject>>>,
    /// Where a vehicle put the player (setX, setY, setZ), for the host's player
    pub player_moved: Cell<Option<[f32; 3]>>,
    /// IsoGameCharacter.setForwardDirection of the player by a vehicle, for the host
    pub player_facing: Cell<Option<[f32; 2]>>,
    /// System.currentTimeMillis(), given by the host each frame
    pub now_ms: Cell<i64>,
    /// The chunks the world scene has loaded
    pub chunks: RefCell<BTreeSet<(i32, i32)>>,
    /// The chunk map of the player as the physics library has it (lowest chunk, width); None: the library does not run.
    /// It goes with the player at once, `chunks` when the scene gets its next snapshot.
    pub chunk_map: Cell<Option<[i32; 3]>>,
    /// The chunks asked of the session's map (`MenuSession::bring_chunks`)
    pub wanted_chunks: RefCell<BTreeSet<(i32, i32)>>,
    /// The keys whose hiding place is chosen, until the session's map has its square
    pub hidden_keys: RefCell<Vec<keys::HiddenKey>>,
    pub world_sounds: RefCell<Vec<VehicleWorldSound>>,
    /// What to send to the physics library, in order
    pub bullet: RefCell<Vec<BulletCall>>,
    /// Lines of DebugType.Vehicle
    pub log: RefCell<Vec<String>>,
    /// The loaded world, set by the host
    pub ground: RefCell<Option<Rc<dyn Ground>>>,
    /// The driving keys of this frame, given by the host
    pub keys: Cell<DrivingKeys>,
    /// IsoChunkMap.chunkGridWidth
    pub chunk_grid_width: Cell<i32>,
    /// ScriptManager's vehicle scripts, by the names asked
    scripts: RefCell<HashMap<String, Rc<VehicleScript>>>,
    /// zombie.vehicles.VehicleType.vehicles
    types: RefCell<Option<Rc<VehicleTypes>>>,
    /// The loot the host's tables have to roll
    pub loot: RefCell<Vec<stats::LootRequest>>,
    /// The database ids of the vehicles removed for good
    pub deleted: RefCell<Vec<i32>>,
    /// IsoObject.HitByVehicle and IsoObject.Hit by a vehicle, made after the vehicles' updates
    pub object_hits: RefCell<Vec<object_hits::ObjectHit>>,
    pub object_damage: RefCell<object_hits::Damages>,
    /// The scene's zombies and corpses, given by the host each frame
    pub pedestrians: RefCell<Vec<pedestrians::Pedestrian>>,
    pub corpses: RefCell<Vec<pedestrians::CorpseAt>>,
    /// The zombies the vehicles touched, for the host
    pub pedestrian_hits: RefCell<Vec<(usize, VehicleHit)>>,
    /// RagdollStateData.lastCollidedVehicle of the zombies that are ragdolls, and how they touch it, for the host
    pub ragdoll_vehicles: RefCell<HashMap<usize, Rc<VehicleObject>>>,
    pub ragdoll_contacts: RefCell<Vec<(usize, RagdollContact)>>,
    /// IsoZombie.addItemToSpawnAtDeath, for the host's zombies: the car keys
    pub death_items: RefCell<Vec<(usize, InventoryItem)>>,
    /// The zombies and the corpses of the vehicle stories, for the host
    pub story_people: RefCell<story_host::StoryPeople>,
    /// The bags of the stories whose loot the host's tables have to roll
    pub bags: RefCell<Vec<story_host::BagRequest>>,
    /// The containers of a building the host's tables have to fill from a list of its story
    pub lists: RefCell<Vec<list_loot::ListRequest>>,
    /// The zombies a collapsing fence throws down (BentFences.collapse), for the host
    pub fence_falls: RefCell<Vec<(usize, fences_bent::FenceFall)>>,
    /// IsoPlayer.triggerMusicIntensityEvent ids of the local player
    pub music: RefCell<Vec<&'static str>>,
    /// The next id of a towing constraint
    pub next_constraint: Cell<i32>,
    /// `BaseVehicle.wheelParams`, a static
    pub wheel_params: Cell<[f32; 24]>,
}

/// A call of zombie.core.physics.Bullet that a vehicle method makes, for `WorldSimulation.update` to run.
#[derive(Clone, Debug, PartialEq)]
pub enum BulletCall {
    AddVehicle {
        id: i16,
        at: [f32; 3],
        rotation: [f32; 4],
        script: String,
    },
    RemoveVehicle(i16),
    SetActive(i16, bool),
    SetStatic(i16, bool),
    Teleport {
        id: i16,
        at: [f32; 3],
        rotation: [f32; 4],
    },
    SetTireInflation(i16, i32, f32),
    SetTireRemoved(i16, i32, bool),
    SetParams(i16, [f32; 24]),
    SetMass(i16, f32),
    Control {
        id: i16,
        engine: f32,
        brake: f32,
        steering: f32,
    },
    SetVelocityMultiplier(i16, f32, f32),
    CentralForce(i16, [f32; 3]),
    Torque(i16, [f32; 3]),
    /// addRopeConstraint (length 1.5) or add6DofConstraint; `handle` is this port's id of it
    AddConstraint {
        handle: i32,
        a: i16,
        b: i16,
        points: [f32; 6],
        rope: bool,
    },
    /// setConstraintERP of the six axes
    SetConstraintErp(i32, f32),
    RemoveConstraint(i32),
}

impl VehicleWorld {
    /// zombie.vehicles.VehicleType.getTypeFromName
    pub fn type_named(&self, name: &str) -> Option<VehicleType> {
        let types = self.types.borrow();
        types.as_ref()?.get_type_from_name(name).cloned()
    }
    /// zombie.vehicles.VehicleType.getRandomVehicleType
    fn types(&self) -> Option<Rc<VehicleTypes>> {
        self.types.borrow().clone()
    }
    pub fn set_types(&self, types: VehicleTypes) {
        *self.types.borrow_mut() = Some(Rc::new(types));
    }
    pub fn call(&self, c: BulletCall) {
        // Bullet's calls before WorldSimulation.create have no world to reach
        self.bullet.borrow_mut().push(c);
    }
    pub fn add_world_sound(&self, at: [i32; 3], radius: i32, volume: i32) {
        self.world_sounds
            .borrow_mut()
            .push(VehicleWorldSound { at, radius, volume });
    }
    /// zombie.vehicles.VehicleManager / VehicleIDMap.get
    pub fn by_id(&self, id: i16) -> Option<Rc<VehicleObject>> {
        let all = self.vehicles.borrow();
        all.iter().find(|v| v.vehicle_id.get() == id).cloned()
    }
}

/// `Object.toString` of a vehicle class
fn java_name(class: &str, o: &impl Sized) -> String {
    format!("{class}@{:x}", hash(o))
}
