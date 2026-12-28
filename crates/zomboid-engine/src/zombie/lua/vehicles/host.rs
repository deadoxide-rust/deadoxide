//! The vehicles' part of a frame of the running game, for the host that has the scene: the chunks that came and went
//! (zombie.vehicles.VehiclesDB2 for what they hold), the physics world, the driver and the vehicles' own update.
use crate::perf;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;

use super::car_controller::DrivingKeys;
use super::draw::{draw_all, VehicleDraw};
use super::pedestrians::{CorpseAt, Pedestrian};
use super::player::PlayerVehicleUse;
use super::stats::LootRequest;
use super::store::{put_in_vehicle, VehicleStore};
use super::story_host::SessionStoryHost;
use super::vehicle::{Chr, VehicleObject};
use super::world_simulation::WorldSimulation;
use super::Cx;
use crate::native::bullet_bridge::BulletBridge;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::physics::physics_meshes::init_physics_meshes;
use crate::zombie::core::physics::ragdoll_builder::RagdollPhysics;
use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::lighting_lights::MovingLights;
use crate::zombie::lua::client_boot::MenuSession;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_items::with_factory;
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::lua::session_world::has_chunk;
use crate::zombie::pathfind::collide_with_obstacles::CollidingVehicle;
use crate::zombie::randomized_world::vehicle_story::ReadyStory;
use crate::zombie::randomized_world::vehicle_story_bodies::randomize_vehicle_story;
use crate::zombie::randomized_world::zone_story_bodies::randomize_zone_story;
use crate::zombie::scripting::model_script::ModelScript;
use crate::zombie::vehicles::base_vehicle as saved;
use crate::zombie::vehicles::spawned_vehicle::SpawnedVehicle;
use crate::zombie::vehicles::vehicle_type::VehicleTypes;
use crate::zombie::vehicles::vehicles_db2::{SqlStore, VehicleBuffer};
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// `IsoChunkLevel.physicsCheck` of a level, with what the library then asks for (`iso::chunk_physics`)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkShape {
    pub chunk: (i32, i32),
    /// The chunk's lowest and highest level
    pub levels: (i32, i32),
    pub level: i32,
    pub command: Vec<u8>,
}

/// What the scene tells of one frame.
#[derive(Debug, Default)]
pub struct VehicleFrame {
    /// The chunks that are new here
    pub loaded: Vec<(i32, i32)>,
    /// The vehicles the making of a chunk decided, once per chunk
    pub spawned: Vec<((i32, i32), Vec<SpawnedVehicle>)>,
    /// The vehicle stories the chunks keep ready
    pub stories: Vec<ReadyStory>,
    pub unloaded: Vec<(i32, i32)>,
    pub shapes: Vec<ChunkShape>,
    /// The chunk map: its lowest chunk and its width
    pub window: [i32; 3],
    /// The meta grid's cells: minX, minY, maxX, maxY
    pub bounds: [i32; 4],
    pub keys: DrivingKeys,
    /// The key "Interact"
    pub interact: bool,
    /// The seconds of the clips Bob_SatChairIn and Bob_SatChairOut
    pub seat_clips: [f32; 2],
    /// The zombies and the corpses near the player
    pub pedestrians: Vec<Pedestrian>,
    pub corpses: Vec<CorpseAt>,
    /// The game is paused: nothing moves
    pub paused: bool,
    pub now_ms: i64,
}

enum Physics {
    Starting(JoinHandle<io::Result<BulletBridge>>),
    Running(Box<WorldSimulation>),
    Failed,
}

/// A vehicle out of the loaded chunks: its database id (-1: not in the database yet) and its fields
type Stored = (i32, Box<saved::BaseVehicle>);

pub struct VehicleHost {
    physics: Physics,
    /// The installation
    root: PathBuf,
    /// The levels of the loaded chunks, and the chunks the library has to be told of
    shapes: HashMap<(i32, i32), Vec<ChunkShape>>,
    changed: HashSet<(i32, i32)>,
    window: Option<[i32; 3]>,
    /// The rows `vehicles.db` had when the game was entered, by chunk, until their chunk comes. Afterwards only the
    /// store's thread uses the file: a read here would wait for its writes (30 ms in a frame).
    // shortcut: about 8 KB a vehicle; read them ahead on a thread if a save has tens of thousands
    rows: HashMap<(i32, i32), Vec<VehicleBuffer>>,
    /// and to write
    store: VehicleStore,
    /// The game writes its save, the chunks too: the session's map can read them
    writes: bool,
    /// Bullet.physicsShapeNameToIndex, once, for the scene to make the levels' commands again
    pub mesh_names: Option<HashMap<String, i32>>,
    /// IsoCell.putInVehicle is done
    seated: bool,
    /// The ids already taken from the database, and the chunks already read
    taken: HashSet<i32>,
    read: HashSet<(i32, i32)>,
    stored: HashMap<(i32, i32), Vec<Stored>>,
    /// zombie.vehicles.VirtualVehicleManager.vehicles: those of unloaded chunks whose engine, alarm or siren still go.
    /// The `VehicleObject` itself stands for the `VirtualVehicle`.
    meta: Vec<Rc<VehicleObject>>,
    ready: bool,
    player: PlayerVehicleUse,
    /// The model scripts drawn
    models: HashMap<String, Option<Arc<ModelScript>>>,
    /// The vehicle stories that wait for their chunks to be here
    stories: Vec<ReadyStory>,
    /// The stories whose `rvsVehicleKeyAddedToZombie` is set: the original never resets it
    keyed_stories: HashSet<String>,
}

fn chunk_of(x: f32, y: f32) -> (i32, i32) {
    (pz_math::fastfloor(x / 8.0), pz_math::fastfloor(y / 8.0))
}

/// Whether a chunk map (lowest chunk, width) has the chunk
pub(super) fn inside([x, y, w]: [i32; 3], (wx, wy): (i32, i32)) -> bool {
    (x..x + w).contains(&wx) && (y..y + w).contains(&wy)
}

impl VehicleHost {
    /// `game_root`: the installation, `save`: the save's folder, `writes`: the game writes its save
    pub fn new(game_root: &Path, save: &Path, writes: bool) -> Self {
        let root: PathBuf = game_root.into();
        let start = std::thread::spawn({
            let root = root.clone();
            move || BulletBridge::start(&root)
        });
        let mut log = Vec::new();
        let store = VehicleStore::new(save, writes, &mut log);
        let file = save.join("vehicles.db");
        let rows = if file.exists() {
            SqlStore::open(&file).and_then(|db| db.load_all())
        } else {
            Ok(HashMap::new())
        };
        let rows = rows.unwrap_or_else(|e| {
            eprintln!("vehicles: {e}");
            HashMap::new()
        });
        for line in log {
            eprintln!("vehicles: {line}");
        }
        VehicleHost {
            physics: Physics::Starting(start),
            root,
            shapes: HashMap::new(),
            changed: HashSet::new(),
            window: None,
            mesh_names: None,
            rows,
            store,
            writes,
            seated: false,
            taken: HashSet::new(),
            read: HashSet::new(),
            stored: HashMap::new(),
            meta: Vec::new(),
            ready: false,
            player: PlayerVehicleUse::default(),
            models: HashMap::new(),
            stories: Vec::new(),
            keyed_stories: HashSet::new(),
        }
    }
    /// Whether the physics library answers
    pub fn has_physics(&self) -> bool {
        matches!(self.physics, Physics::Running(_))
    }
    /// The ragdolls of the physics world, while it answers
    pub fn ragdolls(&self) -> Option<Rc<RagdollPhysics>> {
        match &self.physics {
            Physics::Running(sim) => sim.ragdolls.clone(),
            _ => None,
        }
    }

    /// One frame of the game.
    pub fn step(&mut self, m: &mut MenuSession, mut f: VehicleFrame) {
        let s = Rc::clone(&m.lm.statics);
        let player = m.world_load.player0.clone().map(|p| p as Chr);
        let wanted = s.state.vehicles.wanted_chunks.take();
        let t = perf::span("vehicles: read chunk files");
        // a car that is late appears in front of the player: the roads before the buildings
        let roads = self.stories.iter().filter(|s| s.building.is_none());
        let roads = roads.flat_map(ReadyStory::chunks).collect();
        let brought = m.bring_chunks(wanted, &roads);
        drop(t);
        let cx = &mut Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        match brought {
            Ok(mut still) => {
                still.retain(|c| cx.world().chunks.borrow().contains(c));
                cx.world().wanted_chunks.borrow_mut().extend(still);
            }
            Err(e) => log(cx, format!("a chunk of the session's map: {e}")),
        }
        cx.world().now_ms.set(f.now_ms);
        cx.world().keys.set(f.keys);
        *cx.world().pedestrians.borrow_mut() = std::mem::take(&mut f.pedestrians);
        *cx.world().corpses.borrow_mut() = std::mem::take(&mut f.corpses);
        self.player.frame_step(f.now_ms, f.interact);
        if !self.ready {
            self.ready = true;
            // the vehicles' positions are the physics world's before the library runs too
            let offset = [f.bounds[0] * 256, f.bounds[1] * 256].map(|v| v as f32);
            cx.world().offset.set(offset);
            cx.world().chunk_grid_width.set(f.window[2]);
            if let Err(e) = init_types(cx) {
                log(cx, format!("VehicleType.init: {e:?}"));
            }
        }
        let t = perf::span("vehicles: ground shapes");
        self.start_physics(cx, &f);
        for at in &f.unloaded {
            self.shapes.remove(at);
        }
        for s in f.shapes {
            let known = self.shapes.entry(s.chunk).or_default();
            known.retain(|k| k.level != s.level);
            self.changed.insert(s.chunk);
            known.push(s);
        }
        if let Err(e) = self.chunk_map(f.window) {
            self.fail(cx, &e);
        }
        cx.world()
            .chunk_map
            .set(self.window.filter(|_| self.has_physics()));
        drop(t);
        let t = perf::span("vehicles: chunks in and out");
        for at in f.unloaded {
            self.unload(cx, at);
        }
        for at in f.loaded {
            cx.world().chunks.borrow_mut().insert(at);
            self.load(cx, at);
        }
        drop(t);
        let t = perf::span("vehicles: new vehicles");
        for (at, new) in f.spawned {
            for sv in new {
                let name = sv.vehicle.script_name.clone();
                // IsoChunk.AddVehicles ends with VehiclesDB2.addVehicle
                let made = spawn(cx, at, sv).and_then(|v| self.store.update(cx, &v));
                if let Err(e) = made {
                    log(cx, format!("vehicle {name}: {e:?}"));
                }
            }
        }
        drop(t);
        // a story reads and changes the session's squares: the newest chunk files first
        if self.writes {
            let chunks = f.stories.iter().flat_map(ReadyStory::chunks);
            cx.world().wanted_chunks.borrow_mut().extend(chunks);
        }
        self.stories.extend(f.stories);
        let t = perf::span("vehicles: stories");
        self.run_stories(cx);
        drop(t);
        super::keys::hide_keys(cx);
        for id in cx.world().deleted.take() {
            self.store.remove(id);
        }
        if let (false, Some(p)) = (self.seated, &player) {
            self.seated = put_in_vehicle(cx, p).unwrap_or_else(|e| {
                log(cx, format!("IsoCell.putInVehicle: {e:?}"));
                true
            });
        }
        if f.paused {
            return;
        }
        // GameTime.getPhysicsSecondsSinceLastUpdate: the real seconds, without slow motion
        let mut seconds = 0.0;
        crate::zombie::lua::exposed_game_time::with_game_time(cx.s, |g| {
            seconds = 0.016_666_668 * g.fps_multiplier;
        });
        let t = perf::span("vehicles: physics");
        if let Physics::Running(sim) = &mut self.physics {
            if let Err(e) = sim.update(cx, seconds) {
                self.fail(cx, &e);
            }
        } else if matches!(self.physics, Physics::Failed) {
            cx.world().bullet.borrow_mut().clear();
        }
        drop(t);
        let _t = perf::span("vehicles: update");
        if let Some(p) = &player {
            if let Err(e) = self.player.update(cx, p, f.seat_clips) {
                log(cx, format!("IsoPlayer.updateInternal2: {e:?}"));
            }
        }
        super::update::update_vehicles(cx, seconds);
        self.update_meta(cx);
    }

    /// The rest of zombie.iso.IsoChunk.updateVehicleStory: `randomizeVehicleStory` of the stories whose squares are here,
    /// and `randomizeZoneStory` of the zone stories. Of the buildings one a frame, where the original does each with the
    /// chunk that completed it: seven of them came in one frame of a town (84 ms).
    fn run_stories(&mut self, cx: &mut Cx) {
        let here = cx.world().chunks.borrow().clone();
        // the story goes with its chunk
        self.stories
            .retain(|s| here.contains(&(s.chunk.wx, s.chunk.wy)));
        let mut building = false;
        let (ready, waiting) =
            std::mem::take(&mut self.stories)
                .into_iter()
                .partition(|s: &ReadyStory| {
                    let there = |c| {
                        !self.writes
                            || (has_chunk(&cx.s.state, c)
                                && !cx.world().wanted_chunks.borrow().contains(&c))
                    };
                    let ready = !(building && s.building.is_some())
                        && s.chunks().all(|c| here.contains(&c) && there(c));
                    building |= ready && s.building.is_some();
                    ready
                });
        self.stories = waiting;
        for mut s in ready {
            let class = s.story.class_name().to_string();
            let _t = perf::span(if s.building.is_some() {
                "story: building"
            } else if s.story.zone().is_some() {
                "story: zone"
            } else {
                "story: road"
            });
            s.story.base.rvs_vehicle_key_added_to_zombie = self.keyed_stories.contains(&class);
            let zombies_option = cx.sandbox_int("Zombies").unwrap_or(4);
            let mut host = SessionStoryHost {
                zombies_option,
                cx: &mut *cx,
                store: &mut self.store,
            };
            let r = if let Some(b) = &s.building {
                super::basic_building::randomize_building(&mut host, &class, b)
            } else if s.story.zone().is_some() {
                randomize_zone_story(&mut s.story, &mut host, &s.zone)
            } else {
                randomize_vehicle_story(&mut s.story, &mut host, &s.zone, s.chunk)
            };
            if let Err(e) = r {
                log(cx, format!("{class}: {e:?}"));
            }
            if s.story.base.rvs_vehicle_key_added_to_zombie {
                self.keyed_stories.insert(class);
            }
        }
    }

    /// The vehicles for the renderer.
    pub fn draw(&mut self, m: &mut MenuSession) -> Vec<VehicleDraw> {
        let s = Rc::clone(&m.lm.statics);
        let cx = &mut Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        draw_all(cx, &mut self.models).unwrap_or_else(|e| {
            log(cx, format!("the vehicles' models: {e:?}"));
            Vec::new()
        })
    }

    /// The light the vehicles and the televisions throw on the world.
    pub fn lights(&self, m: &mut MenuSession) -> MovingLights {
        let s = Rc::clone(&m.lm.statics);
        let cx = &Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        let mut out = MovingLights::default();
        for v in s.state.vehicles.vehicles.borrow().iter() {
            if let Err(e) = v.world_lights(cx, &mut out) {
                log(cx, format!("the lights of a vehicle: {e:?}"));
            }
        }
        let televisions = crate::zombie::lua::radio_devices::lamps(&s.state);
        out.lamps.extend(televisions);
        out
    }

    /// The vehicles as those on foot, the doors and the paths meet them.
    pub fn colliding(&self, m: &mut MenuSession) -> Vec<CollidingVehicle> {
        let s = Rc::clone(&m.lm.statics);
        let cx = &Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        let all = s.state.vehicles.vehicles.borrow();
        all.iter().filter_map(|v| v.colliding(cx)).collect()
    }

    /// The end of BaseVehicle.randomizeContainers, once the containers' loot was drawn: `filled` has the bytes of those
    /// of `request`'s parts that got some.
    pub fn fill(&self, m: &mut MenuSession, request: &LootRequest, filled: &[(usize, Vec<u8>)]) {
        let s = Rc::clone(&m.lm.statics);
        let cx = &mut Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        for (i, part) in request.parts.iter().enumerate() {
            let Some(c) = part.get_item_container() else {
                continue;
            };
            // the player may have put something there meanwhile: it stays
            if let Some((_, raw)) = filled.iter().find(|(at, _)| *at == i) {
                match with_factory(cx.s, |f| ItemContainer::from_saved_bytes(raw, f)) {
                    Ok(made) => c.c.borrow_mut().items.extend(made.items),
                    Err(e) => log(cx, format!("the loot of a vehicle: {e:?}")),
                }
            }
            if let Err(e) = request.vehicle.loot_filled(cx, part) {
                log(cx, format!("OnFillContainer: {e:?}"));
            }
        }
    }

    fn fail(&mut self, cx: &Cx, e: &io::Error) {
        log(cx, format!("PZBullet: {e}"));
        if let Some(r) = self.ragdolls() {
            r.close();
        }
        self.physics = Physics::Failed;
    }

    /// zombie.core.physics.WorldSimulation.create, once the library's process answers
    fn start_physics(&mut self, cx: &Cx, f: &VehicleFrame) {
        if !matches!(&self.physics, Physics::Starting(h) if h.is_finished()) {
            return;
        }
        let Physics::Starting(h) = std::mem::replace(&mut self.physics, Physics::Failed) else {
            return;
        };
        let bridge = h
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the bridge's thread panicked")));
        let made = bridge.and_then(|mut b| {
            let c = client(cx.s).map_err(|e| io::Error::other(format!("{e:?}")))?;
            let all = shared(&c).map_err(|e| io::Error::other(format!("{e:?}")))?;
            let meshes = init_physics_meshes(&all.scripts, &all.scripts.vehicles);
            meshes.errors.iter().for_each(|e| log(cx, e.clone()));
            let fs = ZomboidFileSystem::init_again(&self.root).map_err(io::Error::other)?;
            let (ragdoll, hit_reactions) = RagdollPhysics::read_scripts(&fs)?;
            ragdoll.to_bullet(&mut b, false)?;
            let scripts = &all.scripts.vehicles;
            let mut sim = WorldSimulation::create(cx, b, scripts, &meshes, f.bounds, f.window)?;
            // RagdollBuilder.Initialize
            let clips =
                AnimationClips::shared_with_keyframes(&fs, "Human").map_err(io::Error::other)?;
            let bridge = sim.shared_bridge();
            let ragdolls = RagdollPhysics::initialize(bridge, &ragdoll, hit_reactions, &clips)?;
            sim.ragdolls = Some(Rc::new(ragdolls));
            self.mesh_names = Some(meshes.names);
            Ok(sim)
        });
        match made {
            Ok(sim) => {
                self.window = Some(f.window);
                self.physics = Physics::Running(Box::new(sim));
                // the original has the library before the vehicles: the 3 seconds createPhysics gives them start now
                for v in cx.world().vehicles.borrow().iter() {
                    v.set_physics_active(cx, !v.is_waiting_to_reattach_towing_partner());
                    if v.physics_enable.get() {
                        v.physic_active_check.set(f.now_ms + 3000);
                    }
                }
            }
            Err(e) => self.fail(cx, &e),
        }
    }

    /// WorldSimulation.scrollGround*, then the levels that changed
    fn chunk_map(&mut self, to: [i32; 3]) -> io::Result<()> {
        let Physics::Running(sim) = &mut self.physics else {
            return Ok(());
        };
        let mut b = sim.bridge();
        if let Some([x, y, w]) = self.window.filter(|w| *w != to) {
            let (dx, dy) = (to[0] - x, to[1] - y);
            if w != to[2] || dx.abs() >= w || dy.abs() >= w {
                b.activate_chunk_map(0, to[0], to[1], to[2])?;
            } else {
                // Left (0) and Up (2) go to the lower chunks
                for _ in 0..dx.abs() {
                    b.scroll_chunk_map(0, i32::from(dx > 0))?;
                }
                for _ in 0..dy.abs() {
                    b.scroll_chunk_map(0, 2 + i32::from(dy > 0))?;
                }
            }
            self.window = Some(to);
            // the chunks that came into the map are new to the library
            let new = self.shapes.keys().filter(|c| !inside([x, y, w], **c));
            self.changed.extend(new);
        }
        let mut now: Vec<_> = self.changed.iter().copied().collect();
        now.retain(|c| inside(to, *c));
        now.sort_unstable();
        for (wx, wy) in now {
            self.changed.remove(&(wx, wy));
            let mut told = None;
            for s in self.shapes.get(&(wx, wy)).into_iter().flatten() {
                if told.replace(s.levels) != Some(s.levels) {
                    b.set_chunk_min_max_level(wx, wy, s.levels.0, s.levels.1)?;
                }
                b.level_changed(wx, wy, s.level, &s.command)?;
            }
        }
        Ok(())
    }

    /// zombie.iso.IsoChunk.removeFromWorld and VehiclesDB2.unloadChunk
    fn unload(&mut self, cx: &mut Cx, at: (i32, i32)) {
        let _t = perf::span("vehicles: chunk out");
        cx.world().chunks.borrow_mut().remove(&at);
        let mut all = cx.world().vehicles.borrow().clone();
        all.extend(cx.world().add_vehicles.borrow().iter().cloned());
        for v in all {
            if v.chunk.get() != Some(at) || v.is_player_inside() {
                continue;
            }
            let saved = self.store.update(cx, &v).and_then(|()| v.to_saved());
            match saved {
                Ok(data) => {
                    let (x, y, _) = v.xyz();
                    let stored = self.stored.entry(chunk_of(x, y)).or_default();
                    stored.push((v.sql_id.get(), Box::new(data)));
                }
                Err(e) => log(cx, format!("VehiclesDB2.unloadChunk: {e:?}")),
            }
            let goes_on = v.should_update_in_meta(cx);
            if let Err(e) = v.remove_from_world(cx) {
                log(cx, format!("BaseVehicle.removeFromWorld: {e:?}"));
            }
            v.chunk.set(None);
            // VirtualVehicleManager.addToMeta; a virtual vehicle stands still
            match goes_on {
                Ok(true) => {
                    v.jni_speed.set(0.0);
                    v.jni_linear_velocity.set(Default::default());
                    self.meta.push(v);
                }
                Ok(false) => {}
                Err(e) => log(cx, format!("BaseVehicle.shouldUpdateInMeta: {e:?}")),
            }
        }
    }

    /// The vehicles of a chunk that came: those that were here before, those of the
    /// database (VehiclesDB2.WorldStreamerThread.vehicleLoaded, IsoChunk.addToWorld).
    fn load(&mut self, cx: &mut Cx, at: (i32, i32)) {
        if self.read.insert(at) {
            for row in self.rows.remove(&at).unwrap_or_default() {
                // a vehicle in use elsewhere (isVehicleLoaded). NOT PORTED: VirtualVehicleManager, which runs those in
                // the meta (`in_meta`) away from the player; here they wait like the others
                if !self.taken.insert(row.id) {
                    continue;
                }
                let made = with_factory(cx.s, |factory| row.load_vehicle(factory));
                match made {
                    Ok(v) => self
                        .stored
                        .entry(at)
                        .or_default()
                        .push((row.id, Box::new(v))),
                    Err(e) => log(cx, format!("vehicle {} could not be loaded: {e:?}", row.id)),
                }
            }
        }
        // VirtualVehicleManager.removeFromMeta: what ran away from the player goes back with the vehicle
        let back: Vec<_> = {
            let (back, stay) = std::mem::take(&mut self.meta).into_iter().partition(|v| {
                let (x, y, _) = v.xyz();
                chunk_of(x, y) == at
            });
            self.meta = stay;
            back
        };
        for v in back {
            self.keep_meta(cx, &v);
        }
        for (id, mut data) in self.stored.remove(&at).unwrap_or_default() {
            data.saved_physics_z = saved::loaded_physics_z(data.saved_physics_z, data.moving.z);
            let t = perf::span("vehicles: vehicle made from its save");
            let v = VehicleObject::from_saved(cx, &data, true);
            drop(t);
            let _t = perf::span("vehicles: vehicle into the world");
            let made = v.and_then(|v| {
                v.sql_id.set(id);
                v.chunk.set(Some(at));
                v.add_to_world(cx, false)
            });
            if let Err(e) = made {
                log(cx, format!("vehicle {id}: {e:?}"));
            }
        }
    }

    /// The state of a virtual vehicle over the row it left when its chunk went
    fn keep_meta(&mut self, cx: &mut Cx, v: &VehicleObject) {
        match v.to_saved() {
            Ok(data) => {
                let (x, y, _) = v.xyz();
                let rows = self.stored.entry(chunk_of(x, y)).or_default();
                rows.retain(|(id, _)| *id != v.sql_id.get());
                rows.push((v.sql_id.get(), Box::new(data)));
            }
            Err(e) => log(cx, format!("VirtualVehicle.save: {e:?}")),
        }
    }

    /// zombie.vehicles.VirtualVehicleManager.update and VirtualVehicle.update. NOT PORTED: the sounds of a virtual
    /// vehicle (VehicleSounds.update), its wheel on the world map, and the rows marked `inMeta` when a game is loaded.
    fn update_meta(&mut self, cx: &mut Cx) {
        for v in std::mem::take(&mut self.meta) {
            let ran = v
                .update_parts(cx)
                .and_then(|()| v.update_engine(cx))
                .and_then(|()| v.update_alarm(cx))
                .and_then(|()| v.update_world_sounds(cx))
                .and_then(|()| v.should_update_in_meta(cx));
            match ran {
                Ok(true) => self.meta.push(v),
                // stopUpdatingInMeta
                Ok(false) => {
                    if let Err(e) = self.store.update(cx, &v) {
                        log(cx, format!("VirtualVehicle.save: {e:?}"));
                    }
                    self.keep_meta(cx, &v);
                }
                Err(e) => log(cx, format!("VirtualVehicle.update: {e:?}")),
            }
        }
    }

    /// The loaded vehicles written (ChunkSaveWorker.saveChunk, for each `chunk.vehicles`); those of the chunks that went
    /// already are. The game goes on, as after sleeping. What was not written is given back.
    pub fn save_in_game(&mut self, m: &mut MenuSession) -> Vec<String> {
        let s = Rc::clone(&m.lm.statics);
        let cx = &mut Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        for id in cx.world().deleted.take() {
            self.store.remove(id);
        }
        let mut all = cx.world().vehicles.borrow().clone();
        all.extend(cx.world().add_vehicles.borrow().iter().cloned());
        all.extend(self.meta.iter().cloned());
        let mut errors = Vec::new();
        for v in all {
            if let Err(e) = self.store.update(cx, &v) {
                errors.push(format!("vehicle {}: {e:?}", v.sql_id.get()));
            }
        }
        errors.extend(cx.world().log.take());
        errors
    }

    /// `save_in_game` as the game is left: the sounds end and the last rows are waited for.
    pub fn save(&mut self, m: &mut MenuSession) -> Vec<String> {
        let mut errors = self.save_in_game(m);
        let s = Rc::clone(&m.lm.statics);
        let cx = &Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        let mut all = cx.world().vehicles.borrow().clone();
        all.extend(cx.world().add_vehicles.borrow().iter().cloned());
        for v in all {
            v.remove_sounds(cx);
        }
        errors.extend(self.store.close());
        errors
    }
}

fn log(cx: &Cx, line: String) {
    cx.world().log.borrow_mut().push(line);
}

/// zombie.vehicles.VehicleType.init
fn init_types(cx: &Cx) -> Result<(), Fail> {
    let c = client(cx.s)?;
    let scripts = &shared(&c)?.scripts.vehicles;
    let known = |name: &str| crate::zombie::vehicles::vehicle_script_of(scripts, name).is_some();
    let types = VehicleTypes::init(&cx.s.env()?, &known).map_err(Fail::Lua)?;
    cx.world().set_types(types);
    Ok(())
}

/// A vehicle of IsoChunk.AddVehicles, then BaseVehicle.addToWorld
fn spawn(cx: &mut Cx, at: (i32, i32), sv: SpawnedVehicle) -> Result<Rc<VehicleObject>, Fail> {
    let v = VehicleObject::from_saved(cx, &sv.vehicle, false)?;
    *v.zone.borrow_mut() = sv.zone;
    *v.vehicle_type.borrow_mut() = sv.vehicle_type.unwrap_or_default();
    v.do_color.set(sv.do_color);
    v.jni_transform.set(sv.jni_transform);
    v.saved_rot.set(sv.jni_transform.get_rotation());
    v.chunk.set(Some(at));
    v.add_to_world(cx, false)?;
    Ok(v)
}
