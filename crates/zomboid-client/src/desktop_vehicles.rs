//! The vehicles between the world scene and the menu session: the session holds them (they are Lua's objects), the scene
//! holds the chunks. For the session's frame the scene lends its `SceneState`, then follows what the vehicles did.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError};

use winit::application::ApplicationHandler;
use zomboid_engine::org::joml::vector3f::Vector3f;
use zomboid_engine::zombie::characters::iso_player::SavedVehicle;
use zomboid_engine::zombie::characters::iso_zombie_ragdoll::RagdollContact;
use zomboid_engine::zombie::characters::iso_zombie_vehicle::VehicleHit;
use zomboid_engine::zombie::core::physics::ragdoll_builder::RagdollPhysics;
use zomboid_engine::zombie::game_states::game_loading_state::GameLoadingHost;
use zomboid_engine::zombie::inventory::inventory_item::InventoryItem;
use zomboid_engine::zombie::iso::chunk_physics::update_physics_for_level;
use zomboid_engine::zombie::iso::lighting_jni::VehicleFacts;
use zomboid_engine::zombie::iso::lighting_lights::{LightItem, MovingLights};
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_engine::zombie::iso::vector2::Vector2;
use zomboid_engine::zombie::lua::animals::draw::AnimalDraw;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::trap_hits::Blast;
use zomboid_engine::zombie::lua::vehicles::car_controller::DrivingKeys;
use zomboid_engine::zombie::lua::vehicles::draw::VehicleDraw;
use zomboid_engine::zombie::lua::vehicles::fences_bent::FenceFall;
use zomboid_engine::zombie::lua::vehicles::host::{ChunkShape, VehicleFrame, VehicleHost};
use zomboid_engine::zombie::lua::vehicles::list_loot::ListRequest;
use zomboid_engine::zombie::lua::vehicles::pedestrians::CorpseAt;
use zomboid_engine::zombie::lua::vehicles::stats::LootRequest;
use zomboid_engine::zombie::lua::vehicles::story_host::{BagRequest, StoryPeople};
use zomboid_engine::zombie::lua::vehicles::{Cx, Ground};
use zomboid_engine::zombie::pathfind::collide_with_obstacles::CollidingVehicle;
use zomboid_scene::new_chunk_loot::vehicles::{FilledContainers, VehicleLoot};
use zomboid_scene::scene::SceneState;
use zomboid_scene::vehicle_ground::SceneGround;

use crate::desktop_animals::{AnimalCorpses, AnimalRenderers};
use crate::session_ui::SessionInput;
use crate::vehicle_renderer::VehicleRenderer;

/// The world scene of a game started from the menu.
pub trait WorldScene: ApplicationHandler {
    /// The chunks for the session's frame, with what is new in them. None: the vehicles wait.
    fn lend(&mut self, seen: &mut SeenChunks) -> Option<(SceneState, VehicleFrame)>;
    /// Whether the chunks are written to the save.
    fn writes_chunks(&self) -> bool;
    /// The loot of a new vehicle, drawn where the tables are.
    fn vehicle_loot(&mut self, loot: VehicleLoot) -> Option<Receiver<FilledContainers>>;
    /// The chunks come back, with what the vehicles did.
    fn give_back(&mut self, state: SceneState, did: Option<VehicleNews>);
    /// The animals and their corpses as the frame draws them.
    fn show_animals(&mut self, draws: Vec<AnimalDraw>);
    /// The player died: the corpse goes on its square and the player is drawn no more.
    fn add_player_corpse(&mut self, at: (i32, i32, i32), body: IsoDeadBody);
    /// The scene is left for the death screen's new character: the world is written without that player.
    fn close_for_respawn(&mut self);
    /// The new character's room and building are explored.
    fn explore_spawn(&mut self, at: (i32, i32, i32));
}

/// The chunks the session's vehicles know, by the revision their shapes were made from.
#[derive(Default)]
pub struct SeenChunks {
    revisions: HashMap<(i32, i32), u64>,
    /// The chunks whose new vehicles were handed over: a parked chunk comes back with the same list
    spawned: HashSet<(i32, i32)>,
    /// The stories that were handed over, with their chunk (the corner of the building of a building story), the same
    stories: HashSet<(String, i32, i32)>,
    /// Bullet.physicsShapeNameToIndex, once the library has its meshes
    meshes: HashMap<String, i32>,
    /// The levels' commands were made without them: make them all again
    remesh: bool,
    /// The levels with a door that waits for a ragdoll to leave its square
    delayed: HashSet<((i32, i32), i32)>,
}

/// The vehicle the player sits in.
#[derive(Clone, Copy, Debug)]
pub struct SeatView {
    /// What IsoPlayer.save writes of the vehicle
    pub saved: SavedVehicle,
    /// BaseVehicle.getForwardVector, getCurrentSpeedKmHour
    pub forward: Vector3f,
    pub speed_km_hour: f32,
    /// IsoGameCharacter.calcCarSpeedVector
    pub velocity: [f32; 2],
    /// IsoCamera.FrameState.calculateCameraZ: `jniTransform.origin.y / 2.44949`
    pub camera_z: f32,
    /// What the lighting asks of the vehicle; the player's aiming is the scene's
    pub sight: VehicleFacts,
}

/// What the vehicles did in a frame that the scene follows.
#[derive(Debug, Default)]
pub struct VehicleNews {
    /// The player sits in a vehicle
    pub seat: Option<SeatView>,
    /// IsoMovingObject.setX, setY, setZ of the player by a vehicle
    pub player_at: Option<[f32; 3]>,
    /// IsoGameCharacter.setForwardDirection of the player by a vehicle
    pub player_facing: Option<[f32; 2]>,
    /// The zombies the vehicles touched
    pub hits: Vec<(usize, VehicleHit)>,
    /// The squares the blasts of the devices reached
    pub blasts: Vec<Blast>,
    /// The physics world of the ragdolls, and the ragdolls that lie near a vehicle
    pub ragdolls: Option<Rc<RagdollPhysics>>,
    pub ragdoll_contacts: Vec<(usize, RagdollContact)>,
    /// The zombies a collapsing fence throws down
    pub falls: Vec<(usize, FenceFall)>,
    /// IsoZombie.addItemToSpawnAtDeath: the car keys
    pub death_items: Vec<(usize, InventoryItem)>,
    /// The zombies and the corpses of the vehicle stories
    pub story_people: StoryPeople,
    /// IsoPlayer.triggerMusicIntensityEvent ids
    pub music: Vec<&'static str>,
    /// WorldSoundManager.addSound: place, radius, volume
    pub sounds: Vec<([i32; 3], i32, i32)>,
    /// The vehicles as the frame draws them
    pub draws: Vec<VehicleDraw>,
    /// The vehicles as those on foot, the doors and the paths meet them
    pub colliding: Vec<CollidingVehicle>,
    /// The headlights and the lamps of the lightbars
    pub lights: MovingLights,
    /// IsoGameCharacter.getActiveLightItems of the player
    pub light_items: Vec<LightItem>,
    /// IsoPlayer.mechanicsItem, which the session's Lua fills
    pub mechanics_item: Option<BTreeMap<i64, i64>>,
}

#[derive(Default)]
pub struct DesktopVehicles {
    host: Option<VehicleHost>,
    ground: Rc<SceneGround>,
    seen: SeenChunks,
    frame: Option<VehicleFrame>,
    /// The scene writes its chunks, so the vehicles are written too
    writes: bool,
    /// The new vehicles whose loot is being drawn
    waiting: Vec<(LootRequest, Option<Receiver<FilledContainers>>)>,
    /// The bags of the stories, the same
    bags: Vec<(BagRequest, Option<Receiver<FilledContainers>>)>,
    /// The containers of the stories that wait for the loot of a list
    lists: Vec<(ListRequest, Option<Receiver<FilledContainers>>)>,
    /// The host's lines already printed
    printed: usize,
    animal_corpses: AnimalCorpses,
}

impl DesktopVehicles {
    /// Before the session's frame.
    pub fn before(&mut self, w: &mut dyn WorldScene) {
        if let Some((state, frame)) = w.lend(&mut self.seen) {
            *self.ground.0.borrow_mut() = Some(state);
            self.frame = Some(frame);
            self.writes = w.writes_chunks();
        }
    }

    /// The vehicles written as the game is left: what was not is given back.
    pub fn save(&mut self, session: &mut MenuSession) -> Vec<String> {
        let host = self.host.as_mut();
        host.map(|h| h.save(session)).unwrap_or_default()
    }

    /// The vehicles written while the game goes on.
    pub fn save_in_game(&mut self, session: &mut MenuSession) -> Vec<String> {
        let host = self.host.as_mut();
        host.map(|h| h.save_in_game(session)).unwrap_or_default()
    }

    /// The vehicles' step inside the session's frame.
    pub fn step(
        &mut self,
        session: &mut MenuSession,
        root: &Path,
        input: &SessionInput,
        now_ms: i64,
    ) {
        let Some(mut f) = self.frame.take() else {
            return;
        };
        let world = Rc::clone(&session.lm.statics);
        let world = &world.state.vehicles;
        if world.ground.borrow().is_none() {
            let ground: Rc<dyn Ground> = self.ground.clone();
            *world.ground.borrow_mut() = Some(ground);
        }
        f.now_ms = now_ms;
        f.paused = input.paused || input.menu_open;
        let maps = session.key_maps();
        let down = |name: &str| {
            let held = |k: i32| usize::try_from(k).is_ok_and(|k| input.keys.contains(&k));
            maps.which_key_down(name, held) != 0
        };
        f.keys = DrivingKeys {
            left: down("Left"),
            right: down("Right"),
            forward: down("Forward"),
            backward: down("Backward"),
            brake: down("Brake"),
            cruise_control: down("CruiseControl"),
        };
        f.interact = down("Interact");
        let writes = self.writes;
        let host = self.host.get_or_insert_with(|| {
            let save = GameLoadingHost::current_save_dir(session);
            VehicleHost::new(root, Path::new(&save), writes)
        });
        host.step(session, f);
        let t = zomboid_engine::perf::span("vehicles: animals");
        session.tick_animals();
        drop(t);
        // an answer that will not come any more is an empty one
        let ready = |r: &Option<Receiver<_>>| match r.as_ref().map(Receiver::try_recv) {
            Some(Ok(filled)) => Some(filled),
            Some(Err(TryRecvError::Empty)) => None,
            Some(Err(TryRecvError::Disconnected)) | None => Some(Vec::new()),
        };
        self.waiting.retain(|(request, answer)| {
            let filled = ready(answer);
            if let Some(filled) = &filled {
                host.fill(session, request, filled);
            }
            filled.is_none()
        });
        let s = Rc::clone(&session.lm.statics);
        let cx = &mut Cx {
            s: &s,
            t: &mut session.lm.thread,
        };
        self.bags.retain(|(bag, answer)| {
            let Some(filled) = ready(answer) else {
                return true;
            };
            let loot = filled.first().map(|(_, raw)| raw.as_slice());
            if let Err(e) = bag.put_down(cx, loot) {
                let line = format!("the bag {} of a story: {e:?}", bag.item_type);
                world.log.borrow_mut().push(line);
            }
            false
        });
        self.lists.retain(|(request, answer)| {
            let Some(filled) = ready(answer) else {
                return true;
            };
            let loot = filled.first().map(|(_, raw)| raw.as_slice());
            if let Err(e) = request.fill(cx, loot) {
                let line = format!("the {} of a story: {e:?}", request.list);
                world.log.borrow_mut().push(line);
            }
            false
        });
        let log = std::mem::take(&mut *world.log.borrow_mut());
        for line in log {
            self.printed += 1;
            if self.printed <= 200 {
                eprintln!("vehicles: {line}");
            }
        }
    }

    /// After the session's frame.
    pub fn after(&mut self, w: &mut dyn WorldScene, session: &mut MenuSession) {
        // with the scene's ground still here
        let draws = self.host.as_mut().map(|h| h.draw(session));
        let colliding = self.host.as_ref().map(|h| h.colliding(session));
        let lights = self.host.as_ref().map(|h| h.lights(session));
        let state = self.ground.0.borrow_mut().take();
        let Some(state) = state else {
            return;
        };
        let corpses = &mut self.animal_corpses;
        w.show_animals(corpses.draws(session, &state, &self.seen.revisions));
        let statics = Rc::clone(&session.lm.statics);
        let world = &statics.state.vehicles;
        let vehicle = world.player_vehicle.borrow().clone();
        let headlights = vehicle.as_ref().is_some_and(|v| {
            let cx = &mut Cx {
                s: &statics,
                t: &mut session.lm.thread,
            };
            v.headlights_on.get() && v.get_headlight_can_emit_light(cx).unwrap_or(false)
        });
        let news = VehicleNews {
            seat: vehicle.map(|v| SeatView {
                saved: SavedVehicle {
                    x: v.xyz().0,
                    y: v.xyz().1,
                    // the one character there is: the session's player
                    seat: (0..v.get_max_passengers())
                        .find(|i| v.get_character(*i).is_some())
                        .unwrap_or(-1) as i8,
                    running: v.is_engine_running(),
                },
                forward: v.get_forward_vector(),
                speed_km_hour: v.get_current_speed_km_hour(),
                velocity: {
                    let v = v.jni_linear_velocity.get();
                    [v.x, v.z]
                },
                camera_z: v.jni_transform.get().origin.y / 2.44949,
                sight: VehicleFacts {
                    is_driver: v.get_driver().is_some(),
                    reversing: v.get_current_speed_km_hour() < -1.0,
                    headlights_light: headlights,
                    aiming_or_looking: false,
                },
            }),
            player_at: world.player_moved.take(),
            player_facing: world.player_facing.take(),
            hits: world.pedestrian_hits.take(),
            blasts: statics.state.traps.blasts.take(),
            ragdolls: self.host.as_ref().and_then(VehicleHost::ragdolls),
            ragdoll_contacts: world.ragdoll_contacts.take(),
            falls: world.fence_falls.take(),
            death_items: world.death_items.take(),
            story_people: world.story_people.take(),
            music: world.music.take(),
            sounds: world
                .world_sounds
                .take()
                .iter()
                .map(|s| (s.at, s.radius, s.volume))
                .collect(),
            draws: draws.unwrap_or_default(),
            colliding: colliding.unwrap_or_default(),
            lights: lights.unwrap_or_default(),
            light_items: session.active_light_items(),
            mechanics_item: session
                .world_load
                .player0
                .as_ref()
                .map(|p| p.player.borrow().mechanics_item.clone()),
        };
        for request in world.loot.take() {
            let answer = w.vehicle_loot(VehicleLoot {
                script_type: request.script_type.clone(),
                skin: request.skin,
                special_loot_chance: request.special_loot_chance,
                specific: request.specific.clone(),
                bag: None,
                list: None,
                at: request.vehicle.square_at(),
                containers: request.containers(),
            });
            self.waiting.push((request, answer));
        }
        for bag in world.bags.take() {
            let answer = w.vehicle_loot(VehicleLoot {
                at: bag.at,
                bag: Some(bag.times),
                containers: vec![(0, bag.item_type.clone(), 0)],
                ..Default::default()
            });
            self.bags.push((bag, answer));
        }
        for request in world.lists.take() {
            let answer = w.vehicle_loot(VehicleLoot {
                at: request.at,
                list: Some(request.list.into()),
                containers: vec![(0, request.container_type.clone(), request.capacity)],
                ..Default::default()
            });
            self.lists.push((request, answer));
        }
        if self.seen.meshes.is_empty() {
            if let Some(names) = self.host.as_ref().and_then(|h| h.mesh_names.as_ref()) {
                self.seen.meshes = names.clone();
                self.seen.remesh = true;
            }
        }
        w.give_back(state, self.host.is_some().then_some(news));
    }
}

/// zombie.iso.IsoChunkMap.CalcChunkWidth for the window's size
pub(crate) fn chunk_grid_width((w, h): (u32, u32)) -> i32 {
    let del = (w as f32 / 1920.0).max(h as f32 / 1080.0).min(1.0);
    let mut width = (f64::from(13.0 * del) * 1.5) as i32;
    if width / 2 * 2 == width {
        width += 1;
    }
    width.min(19)
}

impl WorldScene for crate::App {
    fn add_player_corpse(&mut self, at: (i32, i32, i32), body: IsoDeadBody) {
        self.drop_player_corpse(at, body);
    }

    fn close_for_respawn(&mut self) {
        self.leave_dead_player();
    }

    fn explore_spawn(&mut self, at: (i32, i32, i32)) {
        if let Some(st) = self.scene.state.as_mut() {
            st.explore_spawn(at);
        }
    }

    fn lend(&mut self, seen: &mut SeenChunks) -> Option<(SceneState, VehicleFrame)> {
        let (player, seat_clips, pedestrians, ragdolls) = {
            let p = self.real_player.as_ref()?;
            (p.position(), p.seat_clips(), p.pedestrians(), p.ragdolls())
        };
        self.live.as_ref()?;
        let mut st = self.scene.state.take()?;
        let mut f = VehicleFrame::default();
        let grid = &st.world.meta_grid;
        f.bounds = [grid.min_x, grid.min_y, grid.max_x, grid.max_y];
        let width = 2 * crate::process_stream_radius() + 1;
        let at = |v: f32| (v / 8.0).floor() as i32 - width / 2;
        f.window = [at(player.x), at(player.y), width];
        f.seat_clips = seat_clips;
        f.pedestrians = pedestrians;
        // a vehicle reaches a body from less than a chunk away, and those the player does not see do not move
        let (cx, cy) = (
            (player.x / 8.0).floor() as i32,
            (player.y / 8.0).floor() as i32,
        );
        for at in (-2..=2).flat_map(|y| (-2..=2).map(move |x| (cx + x, cy + y))) {
            let Some(c) = st.chunk_at(at.0, at.1) else {
                continue;
            };
            for z in c.get_min_level()..=c.get_max_level() {
                let squares = (0..64).filter_map(|i| c.get_grid_square(i % 8, i / 8, z));
                let saves = squares.filter_map(|s| s.save.as_ref());
                let bodies = saves.flat_map(|s| &s.static_moving_objects);
                f.corpses.extend(bodies.map(|b| CorpseAt {
                    at: [b.moving.x, b.moving.y, b.moving.z],
                    angle: b.angle,
                }));
            }
        }
        let here: HashSet<_> = st.chunks.iter().map(|c| (c.wx, c.wy)).collect();
        let gone = seen.revisions.keys().filter(|c| !here.contains(c));
        f.unloaded = gone.copied().collect();
        for c in &f.unloaded {
            seen.revisions.remove(c);
        }
        let remesh = std::mem::take(&mut seen.remesh);
        for c in &mut st.chunks {
            let at = (c.wx, c.wy);
            if !c.vehicles.is_empty() {
                let new = std::mem::take(&mut c.vehicles);
                if seen.spawned.insert(at) {
                    f.spawned.push((at, new));
                }
            }
            if !c.ready_stories.is_empty() {
                let new = std::mem::take(&mut c.ready_stories).into_iter();
                let grid = &mut st.world.meta_grid;
                f.stories.extend(new.filter(|s| {
                    let class = s.story.class_name();
                    // a chunk can have the corners of two buildings
                    let of = s.building.as_ref().map(|b| (b.bounds[0], b.bounds[1]));
                    let (x, y) = of.unwrap_or((s.chunk.wx, s.chunk.wy));
                    let def = s.building.as_ref().map(|b| b.def);
                    let new = seen.stories.insert((class.to_string(), x, y));
                    if let Some(def) = def.filter(|_| new) {
                        let b = &mut grid.building_defs[def.0 as usize];
                        // def.alarmed = false, def.setHasBeenVisited(true), def.setAllExplored(true) of the story, or of
                        // RBBasic after the story of the dead survivor
                        let explored = class.starts_with("RDS")
                            || [
                                "RBOther",
                                "RBTrashed",
                                "RBSafehouse",
                                "RBLooted",
                                "RBStripclub",
                                "RBShopLooted",
                                "RBBurnt",
                                "RBBurntCorpse",
                                "RBBurntFireman",
                            ]
                            .contains(&class);
                        if explored
                            || ["RBHeatBreakAfternoon", "RBPoliceSiege", "RBGunstoreSiege"]
                                .contains(&class)
                        {
                            b.alarmed = false;
                        }
                        if ["RBOther", "RBStripclub", "RBSafehouse"].contains(&class)
                            || class.starts_with("RBBurnt")
                        {
                            b.has_been_visited = true;
                        }
                        if !explored {
                            return new;
                        }
                        for r in &b.rooms {
                            grid.room_defs[r.0 as usize].explored = true;
                        }
                    }
                    new
                }));
            }
            let revision = self.scene.fbo_chunk_revision(at.0, at.1);
            let before = seen.revisions.insert(at, revision);
            if before.is_none() {
                f.loaded.push(at);
            }
            let same = before == Some(revision) && !remesh;
            let levels = (c.get_min_level(), c.get_max_level());
            for level in levels.0..=levels.1 {
                if !seen.delayed.remove(&(at, level)) && same {
                    continue;
                }
                let (sprites, alias) = (&st.world.sprites, &st.world.alias);
                let ragdolls = ragdolls.as_deref();
                let (command, delayed) =
                    update_physics_for_level(c, level, sprites, alias, &seen.meshes, ragdolls);
                if delayed {
                    seen.delayed.insert((at, level));
                }
                f.shapes.push(ChunkShape {
                    chunk: at,
                    levels,
                    level,
                    command,
                });
            }
        }
        Some((st, f))
    }

    fn writes_chunks(&self) -> bool {
        self.writes_chunks
    }

    fn vehicle_loot(&mut self, loot: VehicleLoot) -> Option<Receiver<FilledContainers>> {
        let answer = self.async_stream.as_ref()?.vehicle_loot(loot);
        answer.inspect_err(|e| log::error!("{e}")).ok()
    }

    fn show_animals(&mut self, draws: Vec<AnimalDraw>) {
        let Some(live) = &mut self.live else {
            return;
        };
        if live.animals.is_none() && !draws.is_empty() {
            match AnimalRenderers::new(&self.root) {
                Ok(animals) => live.animals = Some(animals),
                Err(e) => log::error!("{e}"),
            }
        }
        if let Some(animals) = &mut live.animals {
            animals.show(draws);
        }
    }

    fn give_back(&mut self, state: SceneState, did: Option<VehicleNews>) {
        self.scene.state = Some(state);
        let (Some(p), Some(did)) = (&mut self.real_player, did) else {
            return;
        };
        if let Some(st) = &mut self.scene.state {
            // the worker opens and closes the doors
            if st.set_live_vehicles(&did.colliding) {
                if let Some(Err(e)) = self
                    .async_stream
                    .as_ref()
                    .map(|w| w.set_vehicles(did.colliding))
                {
                    log::error!("{e}");
                }
            }
        }
        p.mechanics_item = did.mechanics_item.or(p.mechanics_item.take());
        p.light_items = Some(did.light_items);
        p.vehicle = did.seat;
        p.seated = did.seat.map(|s| Vector2::new(s.forward.x, s.forward.z));
        if let Some(at) = did.player_at {
            p.collision.place(&self.scene, at);
            p.collision.sync(&mut p.controller.player);
        }
        if let Some([x, y]) = did.player_facing {
            p.controller.player.base.forward_direction = Vector2::new(x, y);
        }
        p.vehicle_hits(&did.hits);
        p.set_ragdolls(did.ragdolls, &did.ragdoll_contacts);
        p.fence_falls(&did.falls);
        p.blasts(&self.scene, &mut self.world.zombies, &did.blasts);
        p.death_items(did.death_items);
        p.queue_story_people(did.story_people);
        did.music
            .into_iter()
            .for_each(crate::desktop_player::ambience::music_event);
        for (at, radius, volume) in did.sounds {
            p.vehicle_noise(at, radius, volume);
        }
        if let Some(live) = &mut self.live {
            let gfx = &mut live.gfx;
            gfx.vehicle_lights = did.lights;
            let (device, format) = (&gfx.device, gfx.format);
            let renderer = || (VehicleRenderer::new(device, format, &self.root), Vec::new());
            gfx.vehicles.get_or_insert_with(renderer).1 = did.draws;
        }
    }
}
