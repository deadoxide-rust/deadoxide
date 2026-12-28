//! Desktop-only queue between the rendering thread and the world-generation thread.
//!
//! `zombie.iso.WorldStreamer.addJob` queues I/O/generation away from the main thread;
//! `zombie.iso.IsoChunkMap.updateInternal` incorporates a bounded amount of completed
//! work per update. This Rust runtime mirrors the scheduling boundary, using a
//! separate, thread-local WorldGen context because the Java-equivalent generator
//! deliberately contains non-Send Rc-backed Lua-derived data.
//!
//! No GPU resources or game window handles cross this channel. The render-side
//! scene remains fully usable for movement, doors and collision while jobs run.

use crate::new_chunk_loot::vehicles::{FilledContainers, VehicleLoot};
use crate::new_chunk_loot::NewChunkLoot;
use crate::scene::erosion::ErosionStart;
use crate::scene::metal_barricade::{DoorMetalTarget, MetalBarricadeMutation};
use crate::scene::{
    load_streaming_with_menu, DoorTarget, FloorGlassTarget, MenuWorld, Scene, StreamReport,
    StreamSnapshot, StreamSnapshotCache, WindowTarget,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::thread;
use zomboid_content::atlas::SharedDecodedPages;
use zomboid_engine::zombie::characters::iso_zombie_thump::LiveThumpBatch;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::inventory::item_picker_roll::tables::LootTables;
use zomboid_engine::zombie::iso::iso_world::SharedWorldMetadata;
use zomboid_engine::zombie::iso::streaming_window::ChunkWindow;
use zomboid_engine::zombie::lua::exposed_doors::WorldRequest;
use zomboid_engine::zombie::lua::lua_manager::LuaManager;
use zomboid_engine::zombie::pathfind::collide_with_obstacles::CollidingVehicle;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;

enum Command {
    Move {
        x: f32,
        y: f32,
    },
    Door {
        x: f32,
        y: f32,
        z: i32,
    },
    DoorTarget {
        target: DoorTarget,
    },
    /// The session's vehicles as they are now
    Vehicles(Vec<CollidingVehicle>),
    Object(WorldRequest),
    Corpse(Box<crate::scene::corpses::CorpseDrop>),
    CloseMetalDoor {
        target: DoorMetalTarget,
    },
    Window {
        target: WindowTarget,
    },
    WindowMutation {
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
    },
    BreakWindowLock {
        target: WindowTarget,
    },
    RemoveWindowGlass {
        target: WindowTarget,
    },
    PickupFloorGlass {
        target: FloorGlassTarget,
    },
    Priority {
        wx: i32,
        wy: i32,
    },
    /// The game's time, for the loot of the chunks made from now on.
    Clock {
        clock: Box<GameTime>,
    },
    /// The loot of a vehicle the session made.
    VehicleLoot {
        loot: Box<VehicleLoot>,
        reply: Sender<FilledContainers>,
    },
    SaveChanged {
        reply: Sender<Result<usize, String>>,
    },
    HotSave,
    ExportNative {
        request: crate::scene::NativeInteractionExport,
        reply: Sender<Result<usize, String>>,
    },
    LockMutation {
        mutation: crate::scene::locks::LockMutation,
        reply: Sender<Result<(), String>>,
    },
    DoorMetalMutation {
        mutation: MetalBarricadeMutation<DoorMetalTarget>,
        reply: Sender<Result<(), String>>,
    },
    MetalMutation {
        mutation: crate::scene::metal_barricade::MetalBarricadeMutation,
        reply: Sender<Result<(), String>>,
    },
    ZombieThump {
        batch: LiveThumpBatch,
        reply: Sender<Result<(), String>>,
    },
}

#[allow(clippy::large_enum_variant)] // one message per stream job, moved once; boxing buys nothing here
pub enum Completion {
    Prepared(StreamSnapshot),
    /// Acknowledged after any changed snapshot, or immediately for a denial.
    DoorResult {
        target: DoorTarget,
        result: Result<bool, String>,
    },
    WindowResult {
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
        result: Result<(), String>,
    },
    DoorMetalResult {
        mutation: MetalBarricadeMutation<DoorMetalTarget>,
    },
    /// The corresponding authoritative Prepared snapshot precedes this in FIFO.
    /// This event does not itself mean the renderer has accepted that snapshot.
    ThumpResult {
        result: Result<(), String>,
    },
    /// `hot_save` wrote chunks: the player and the session's files are due (ChunkSaveWorker.HotsaveAncilliarySystems)
    HotSaved,
    Failed(String),
}

/// A world this session makes and writes (`--persist-worldgen`): what its worker needs beside the save.
pub struct NewWorld {
    pub sandbox: SandboxOptions,
    pub clock: GameTime,
    /// The folder the game's Lua is told is its cache directory.
    pub cache_dir: String,
}

// Bound the expensive prepared snapshots, not authoritative mutations or
// atlas deltas. The worker may hold one more completion while publishing.
const COMPLETION_BACKLOG: usize = 4;

/// Chunks of one publication: each one also prepares the 8 chunks around it again, and chunks loaded together share them.
const CHUNKS_PER_PUBLICATION: usize = 4;

fn poll_budget(ready: usize, width: usize) -> usize {
    if ready == 0 {
        0
    } else {
        (1 + ready.saturating_mul(3) / width).min(ready)
    }
}

/// Native WorldStreamer: one worker owns its isolated loading context for its lifetime.
/// Requests are coalesced before each batch, so turning around or teleporting does not
/// force the worker to finish an obsolete destination's entire chunk window.
pub struct AsyncWorldStreamer {
    sender: Sender<Command>,
    receiver: Receiver<Completion>,
    last_requested: ChunkWindow,
    last_position: (f32, f32),
    last_urgent: Option<(i32, i32)>,
    pending: VecDeque<Completion>,
    last_clock_hour: Option<i64>,
}

impl AsyncWorldStreamer {
    /// Spawn after the initial visible scene has loaded. Initialization of the worker's
    /// independent generation context happens *on* the worker, not during this call.
    pub fn spawn(
        root: PathBuf,
        save: Option<PathBuf>,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
    ) -> Result<Self, String> {
        Self::spawn_with_cache(root, save, player, radius, persist_worldgen, None)
    }

    pub fn spawn_with_cache(
        root: PathBuf,
        save: Option<PathBuf>,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
        shared: Option<SharedDecodedPages>,
    ) -> Result<Self, String> {
        Self::spawn_with_metadata(root, save, player, radius, persist_worldgen, shared, None)
    }

    pub fn spawn_with_metadata(
        root: PathBuf,
        save: Option<PathBuf>,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
        shared: Option<SharedDecodedPages>,
        metadata: Option<SharedWorldMetadata>,
    ) -> Result<Self, String> {
        Self::spawn_with_menu(
            root,
            save,
            player,
            radius,
            persist_worldgen,
            shared,
            metadata,
            None,
        )
    }

    /// `spawn_with_metadata` whose world starts from the menu session's scripts and meta grid (`scene::MenuWorld`).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_with_menu(
        root: PathBuf,
        save: Option<PathBuf>,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
        shared: Option<SharedDecodedPages>,
        metadata: Option<SharedWorldMetadata>,
        menu: Option<MenuWorld>,
    ) -> Result<Self, String> {
        Self::spawn_inner(
            root,
            save,
            player,
            radius,
            persist_worldgen,
            shared,
            metadata,
            menu,
            None,
        )
    }

    /// A worker that makes and writes the new chunks of a world, fills their containers and keeps what changes in all of
    /// them; without `persist_worldgen` one that only gives the corpses their loot.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_new_world(
        root: PathBuf,
        save: PathBuf,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
        shared: Option<SharedDecodedPages>,
        metadata: Option<SharedWorldMetadata>,
        menu: Option<MenuWorld>,
        new_world: NewWorld,
    ) -> Result<Self, String> {
        Self::spawn_inner(
            root,
            Some(save),
            player,
            radius,
            persist_worldgen,
            shared,
            metadata,
            menu,
            Some(new_world),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_inner(
        root: PathBuf,
        save: Option<PathBuf>,
        player: (f32, f32),
        radius: i32,
        persist_worldgen: bool,
        shared: Option<SharedDecodedPages>,
        metadata: Option<SharedWorldMetadata>,
        menu: Option<MenuWorld>,
        new_world: Option<NewWorld>,
    ) -> Result<Self, String> {
        let window = ChunkWindow::for_player(player.0, player.1, radius)?;
        let (sender, request_rx) = mpsc::channel();
        // Keep FIFO authoritative results, but stop the worker at publish
        // when the foreground cannot incorporate them quickly enough.
        let (completion_tx, receiver) = mpsc::sync_channel(COMPLETION_BACKLOG);
        thread::Builder::new()
            .name("World Streamer".to_owned())
            .spawn(move || {
                run_worker(
                    root,
                    save,
                    player,
                    radius,
                    persist_worldgen,
                    request_rx,
                    completion_tx,
                    shared,
                    metadata,
                    menu,
                    new_world,
                )
            })
            .map_err(|e| format!("starting World Streamer: {e}"))?;
        Ok(Self {
            sender,
            receiver,
            last_requested: window,
            last_position: player,
            last_urgent: None,
            pending: VecDeque::new(),
            last_clock_hour: None,
        })
    }

    /// Nonblocking, deduplicated requests; the worker picks up the latest target.
    pub fn request(&mut self, x: f32, y: f32) -> Result<(), String> {
        let next = ChunkWindow::for_player(x, y, self.last_requested.radius)?;
        // WorldStreamer.ChunkComparator.init reads the player's current and
        // previous positions for each sorting pass, even inside one chunk.
        if next != self.last_requested {
            self.last_urgent = None;
        }
        if next != self.last_requested || self.last_position != (x, y) {
            self.sender
                .send(Command::Move { x, y })
                .map_err(|e| format!("world streaming thread stopped: {e}"))?;
            self.last_requested = next;
            self.last_position = (x, y);
        }
        Ok(())
    }

    /// Schedule a missing collision square ahead of a moving character. This
    /// does not make an unloaded square walkable: it only reorders pending work.
    /// Returns true if a new hint was placed on the queue (for rate-limited logs).
    pub fn prioritize_chunk(
        &mut self,
        wx: i32,
        wy: i32,
        player: (f32, f32),
    ) -> Result<bool, String> {
        if self.last_urgent == Some((wx, wy)) {
            return Ok(false);
        }
        // Reactivate the worker if it already finished the current window.
        self.sender
            .send(Command::Move {
                x: player.0,
                y: player.1,
            })
            .map_err(|e| format!("world streaming thread stopped: {e}"))?;
        self.sender
            .send(Command::Priority { wx, wy })
            .map_err(|e| format!("world streaming thread stopped: {e}"))?;
        self.last_urgent = Some((wx, wy));
        Ok(true)
    }

    pub fn toggle_door(&self, x: f32, y: f32, z: i32) -> Result<(), String> {
        self.sender
            .send(Command::Door { x, y, z })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// The session's vehicles, for the doors they stand in.
    pub fn set_vehicles(&self, all: Vec<CollidingVehicle>) -> Result<(), String> {
        self.sender
            .send(Command::Vehicles(all))
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// Context-selected exact door; never search for a different nearby door.
    pub fn toggle_door_target(&self, target: DoorTarget) -> Result<(), String> {
        self.sender
            .send(Command::DoorTarget { target })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// A door or curtain a script changed.
    pub fn set_object(&self, r: WorldRequest) -> Result<(), String> {
        self.sender
            .send(Command::Object(r))
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// What a new vehicle's containers hold, drawn on the thread that has the loot tables.
    pub fn vehicle_loot(&self, loot: VehicleLoot) -> Result<Receiver<FilledContainers>, String> {
        let (reply, answer) = std::sync::mpsc::channel();
        let loot = Box::new(loot);
        self.sender
            .send(Command::VehicleLoot { loot, reply })
            .map_err(|e| format!("world streaming thread stopped: {e}"))?;
        Ok(answer)
    }

    /// A corpse for the scene that owns the chunks, published like the other changes.
    pub fn add_corpse(&self, drop: crate::scene::corpses::CorpseDrop) -> Result<(), String> {
        self.sender
            .send(Command::Corpse(Box::new(drop)))
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    pub fn close_door_for_metal(&self, target: DoorMetalTarget) -> Result<(), String> {
        self.sender
            .send(Command::CloseMetalDoor { target })
            .map_err(|e| e.to_string())
    }

    /// The worker owns the authoritative chunk. Apply only there and publish
    /// through the same FIFO as older snapshots, avoiding optimistic overwrite.
    pub fn toggle_window(&self, target: WindowTarget) -> Result<(), String> {
        self.sender
            .send(Command::Window { target })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    pub fn mutate_window(
        &self,
        target: WindowTarget,
        mutation: zomboid_engine::zombie::characters::player_window::WindowMutation,
    ) -> Result<(), String> {
        self.sender
            .send(Command::WindowMutation { target, mutation })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    pub fn break_window_lock(&self, target: WindowTarget) -> Result<(), String> {
        self.sender
            .send(Command::BreakWindowLock { target })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    pub fn remove_window_glass(&self, target: WindowTarget) -> Result<(), String> {
        self.sender
            .send(Command::RemoveWindowGlass { target })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// World half of a completed floor pickup. The future inventory action
    /// must coordinate its item reward with the authoritative snapshot.
    pub fn pickup_floor_glass(&self, target: FloorGlassTarget) -> Result<(), String> {
        self.sender
            .send(Command::PickupFloorGlass { target })
            .map_err(|e| format!("world streaming thread stopped: {e}"))
    }

    /// Commit a prevalidated inventory/lock transition in worker order.
    /// While blocked the desktop cannot perform another inventory action.
    pub fn apply_lock_mutation(
        &mut self,
        mutation: crate::scene::locks::LockMutation,
    ) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::LockMutation { mutation, reply })
            .map_err(|e| e.to_string())?;
        loop {
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => {
                    return Err("lock mutation worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(50))
            {
                Ok(c) => self.pending.push_back(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return rx.recv().map_err(|e| e.to_string())?
                }
            }
        }
    }

    /// Queue native IsoZombie thump effects on the worker-owned scene. A successful
    /// return acknowledges mutation and enqueue of the authoritative snapshot,
    /// not foreground `accept_stream_snapshot` or GPU/FBO publication. The
    /// foreground must consume `Prepared` then `ThumpResult` in FIFO order.
    /// While awaiting worker acknowledgement, drain the bounded publication
    /// channel into `pending` to avoid deadlock when earlier snapshots fill it.
    /// Desktop submission is nonblocking. Completion is acknowledged only
    /// after the authoritative snapshot reaches the foreground.
    pub fn queue_zombie_thump_batch(&mut self, batch: LiveThumpBatch) -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        let (reply, _rx) = mpsc::channel();
        self.sender
            .send(Command::ZombieThump { batch, reply })
            .map_err(|e| format!("zombie thump worker stopped: {e}"))
    }

    pub fn apply_zombie_thump_batch(&mut self, batch: LiveThumpBatch) -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::ZombieThump { batch, reply })
            .map_err(|e| format!("zombie thump worker stopped: {e}"))?;
        loop {
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => {
                    return Err("zombie thump worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(50))
            {
                Ok(c) => self.pending.push_back(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return rx.recv().map_err(|e| e.to_string())?
                }
            }
        }
    }

    pub fn apply_metal_mutation(
        &mut self,
        mutation: crate::scene::metal_barricade::MetalBarricadeMutation,
    ) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::MetalMutation { mutation, reply })
            .map_err(|e| e.to_string())?;
        loop {
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => {
                    return Err("metal mutation worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(50))
            {
                Ok(c) => self.pending.push_back(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return rx.recv().map_err(|e| e.to_string())?
                }
            }
        }
    }

    pub fn apply_door_metal_mutation(
        &mut self,
        mutation: MetalBarricadeMutation<DoorMetalTarget>,
    ) -> Result<(), String> {
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::DoorMetalMutation { mutation, reply })
            .map_err(|e| e.to_string())?;
        loop {
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => {
                    return Err("door metal worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(50))
            {
                Ok(c) => self.pending.push_back(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return rx.recv().map_err(|e| e.to_string())?
                }
            }
        }
    }

    /// Tells the worker the game's time, once per game hour.
    pub fn set_clock(&mut self, clock: &GameTime) -> Result<(), String> {
        let hour = clock.get_world_age_hours() as i64;
        if self.last_clock_hour == Some(hour) {
            return Ok(());
        }
        self.last_clock_hour = Some(hour);
        let clock = Box::new(clock.clone());
        self.sender
            .send(Command::Clock { clock })
            .map_err(|e| e.to_string())
    }

    /// Asks for `Scene::hot_save_chunks`; the answer is `Completion::HotSaved`, if anything was written.
    pub fn hot_save(&self) -> Result<(), String> {
        self.sender
            .send(Command::HotSave)
            .map_err(|e| e.to_string())
    }

    /// Close-time barrier: the worker writes every changed chunk (`Scene::save_changed_chunks`).
    pub fn save_changed_chunks(&mut self) -> Result<usize, String> {
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::SaveChanged { reply })
            .map_err(|e| e.to_string())?;
        self.wait_for_count(&rx)
    }

    /// Close-time barrier: export from the authoritative worker after earlier mutations.
    /// Drain its bounded publication channel while awaiting the reply.
    pub fn export_native_interactions(
        &mut self,
        request: crate::scene::NativeInteractionExport,
    ) -> Result<usize, String> {
        let (reply, rx) = mpsc::channel();
        self.sender
            .send(Command::ExportNative { request, reply })
            .map_err(|e| e.to_string())?;
        self.wait_for_count(&rx)
    }

    /// Waits for a reply while taking the completions the worker may be blocked on.
    fn wait_for_count(&mut self, rx: &Receiver<Result<usize, String>>) -> Result<usize, String> {
        loop {
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => {
                    return Err("native export worker disconnected".into())
                }
                Err(TryRecvError::Empty) => {}
            }
            match self
                .receiver
                .recv_timeout(std::time::Duration::from_millis(50))
            {
                Ok(c) => self.pending.push_back(c),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return rx.recv().map_err(|e| e.to_string())?
                }
            }
        }
    }

    /// Whether the worker has a completion to hand out (nothing is taken: `poll` returns it later).
    pub fn has_completion(&mut self) -> bool {
        while self.pending.len() < COMPLETION_BACKLOG {
            match self.receiver.try_recv() {
                Ok(value) => self.pending.push_back(value),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.pending.is_empty() {
                        self.pending.push_back(Completion::Failed(
                            "World Streamer disconnected".to_owned(),
                        ));
                    }
                    break;
                }
            }
        }
        !self.pending.is_empty()
    }

    /// IsoChunkMap.updateInternal: `count = 1 + ready * 3 / chunkGridWidth`.
    /// `WorldStreamer.threadLoop` prepares one job at a time independently;
    /// the main thread consumes a queue-sized budget of completed jobs per frame.
    /// Preserve FIFO order for stateful WorldGen/atlas deltas.
    pub fn poll(&mut self) -> Vec<Completion> {
        // Do not drain an arbitrarily replenished channel into an unbounded
        // local queue. The renderer also gates polls while it owns a batch.
        while self.pending.len() < COMPLETION_BACKLOG {
            match self.receiver.try_recv() {
                Ok(value) => self.pending.push_back(value),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.pending.is_empty() {
                        self.pending.push_back(Completion::Failed(
                            "World Streamer disconnected".to_owned(),
                        ));
                    }
                    break;
                }
            }
        }
        if self.pending.is_empty() {
            return Vec::new();
        }
        let width = (2 * self.last_requested.radius + 1) as usize;
        let budget = poll_budget(self.pending.len(), width);
        self.pending.drain(..budget).collect()
    }
}

fn publish(
    scene: &mut Scene,
    cache: &mut StreamSnapshotCache,
    tx: &SyncSender<Completion>,
    report: StreamReport,
    include_atlas: bool,
) -> bool {
    let start = std::time::Instant::now();
    let response = scene
        .stream_snapshot(cache, report, include_atlas)
        .map(Completion::Prepared)
        .unwrap_or_else(|e| Completion::Failed(format!("stream snapshot: {e}")));
    log::debug!(
        "World Streamer snapshot prepared in {:.1}ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    tx.send(response).is_ok()
}

#[allow(clippy::too_many_arguments)]
fn handle_command(
    scene: &mut Scene,
    cache: &mut StreamSnapshotCache,
    command: Command,
    tx: &SyncSender<Completion>,
    target: &mut Option<(f32, f32)>,
    previous: &mut (f32, f32),
    priority: &mut Option<(i32, i32)>,
    changed: &mut bool,
) -> bool {
    // the scripts' changes before a command that publishes or answers
    if !matches!(
        command,
        Command::Object(_)
            | Command::Move { .. }
            | Command::Clock { .. }
            | Command::Priority { .. }
            | Command::Vehicles(_)
    ) && std::mem::take(changed)
        && !publish(scene, cache, tx, StreamReport::default(), true)
    {
        return false;
    }
    match command {
        Command::ZombieThump { batch, reply } => {
            let result = scene.apply_zombie_thump_batch_unrebuilt(&batch);
            if result.is_ok() {
                // Publish before acknowledging. Any prior prepared snapshots
                // stay ahead of this mutation, preserving authoritative order.
                let snapshot = match scene.stream_snapshot(cache, StreamReport::default(), false) {
                    Ok(snapshot) => snapshot,
                    Err(e) => {
                        let message = format!("zombie thump snapshot failed after mutation: {e}");
                        let _ = tx.send(Completion::Failed(message.clone()));
                        let _ = reply.send(Err(message));
                        return false;
                    }
                };
                if tx.send(Completion::Prepared(snapshot)).is_err() {
                    let _ = reply.send(Err("zombie thump snapshot channel disconnected".into()));
                    return false;
                }
            }
            if tx
                .send(Completion::ThumpResult {
                    result: result.clone(),
                })
                .is_err()
            {
                let _ = reply.send(Err("zombie thump result channel disconnected".into()));
                return false;
            }
            let _ = reply.send(result);
            true
        }
        Command::DoorMetalMutation { mutation, reply } => {
            let result = scene.apply_metal_barricade_unrebuilt(mutation);
            if result.is_ok() {
                let snapshot = match scene.stream_snapshot(cache, StreamReport::default(), false) {
                    Ok(s) => s,
                    Err(e) => {
                        let message = format!("door metal snapshot failed after mutation: {e}");
                        let _ = tx.send(Completion::Failed(message.clone()));
                        let _ = reply.send(Err(message));
                        return false;
                    }
                };
                if tx.send(Completion::Prepared(snapshot)).is_err() {
                    return false;
                }
                if tx.send(Completion::DoorMetalResult { mutation }).is_err() {
                    return false;
                }
            }
            let _ = reply.send(result);
            true
        }
        Command::MetalMutation { mutation, reply } => {
            let result = scene.apply_metal_barricade_unrebuilt(mutation);
            if result.is_ok() {
                // The render-side consumer must acknowledge the exact FIFO
                // publication, not overwrite it with a speculative rebuild.
                let snapshot = match scene.stream_snapshot(cache, StreamReport::default(), false) {
                    Ok(s) => s,
                    Err(e) => {
                        let message = format!("metal snapshot failed after mutation: {e}");
                        let _ = tx.send(Completion::Failed(message.clone()));
                        let _ = reply.send(Err(message));
                        return false;
                    }
                };
                if tx.send(Completion::Prepared(snapshot)).is_err() {
                    return false;
                }
                if tx.send(Completion::WindowResult{target:mutation.target,
                    mutation:zomboid_engine::zombie::characters::player_window::WindowMutation::MetalWorkReady,
                    result:Ok(())}).is_err(){return false;}
            }
            let _ = reply.send(result);
            true
        }
        Command::LockMutation { mutation, reply } => {
            let result = scene.apply_lock_mutation_unrebuilt(mutation);
            if result.is_ok() && !publish(scene, cache, tx, StreamReport::default(), false) {
                // The authoritative scene was changed. A dead client cannot
                // continue its inventory transaction or export this worker.
                return false;
            }
            let _ = reply.send(result);
            true
        }
        // `run_worker` keeps the clock of the loot
        Command::Clock { clock } => {
            scene.set_world_age(clock.get_world_age_hours() as f32);
            scene.set_erosion_clock(*clock);
            true
        }
        // the scene that is drawn takes the blood by itself
        Command::Object(r @ WorldRequest::Blood { .. }) => {
            if let Err(e) = scene.set_object_unrebuilt(&r) {
                log::error!("blood: {e}");
            }
            scene.take_changed_blood();
            true
        }
        Command::SaveChanged { reply } => {
            let _ = reply.send(
                scene
                    .save_changed_chunks(true)
                    .map_err(|e| format!("{e:#}")),
            );
            true
        }
        Command::HotSave => match scene.hot_save_chunks() {
            Ok(0) => true,
            Ok(_) => tx.send(Completion::HotSaved).is_ok(),
            Err(e) => {
                log::error!("hot save: {e:#}");
                true
            }
        },
        Command::ExportNative { request, reply } => {
            let _ = reply.send(scene.export_native_interactions(request));
            true
        }
        Command::Move { x, y } => {
            if let Some((old_x, old_y)) = *target {
                *previous = (old_x, old_y);
            }
            *target = Some((x, y));
            true
        }
        Command::Priority { wx, wy } => {
            *priority = Some((wx, wy));
            true
        }
        Command::Door { x, y, z } => {
            if scene.toggle_door_near_unrebuilt(x, y, z) {
                publish(scene, cache, tx, StreamReport::default(), false)
            } else {
                true
            }
        }
        // published once for all that wait: a garden changes each of its plants, and the new chunks come after them
        Command::Object(r) => match scene.set_object_unrebuilt(&r) {
            Ok(()) => {
                *changed = true;
                true
            }
            Err(e) => {
                log::error!("a script's change of the world, {r:?}: {e}");
                true
            }
        },
        // answered by `fill_corpse`
        Command::VehicleLoot { .. } => true,
        Command::Corpse(drop) => match scene.add_corpse_unrebuilt(&drop) {
            Ok(()) => publish(scene, cache, tx, StreamReport::default(), false),
            Err(e) => {
                log::error!("a corpse at {:?}: {e}", drop.at);
                true
            }
        },
        Command::CloseMetalDoor { target } => {
            let result = scene.close_door_for_metal_unrebuilt(target);
            if matches!(result, Ok(true))
                && !publish(scene, cache, tx, StreamReport::default(), false)
            {
                return false;
            }
            tx.send(Completion::DoorResult {
                target: target.door,
                result,
            })
            .is_ok()
        }
        Command::Vehicles(all) => {
            if let Some(st) = scene.state.as_mut() {
                st.set_live_vehicles(&all);
            }
            true
        }
        Command::DoorTarget { target } => {
            let result = scene.toggle_door_target_unrebuilt(target);
            if matches!(result, Ok(true))
                && !publish(scene, cache, tx, StreamReport::default(), false)
            {
                return false;
            }
            tx.send(Completion::DoorResult { target, result }).is_ok()
        }
        Command::Window { target } => match scene.toggle_window_unrebuilt(target) {
            Ok(()) => publish(scene, cache, tx, StreamReport::default(), false),
            Err(e) => tx
                .send(Completion::Failed(format!("window mutation: {e}")))
                .is_ok(),
        },
        Command::WindowMutation { target, mutation } => {
            let result = scene.mutate_window_unrebuilt(target, mutation);
            if result.is_ok() && !publish(scene, cache, tx, StreamReport::default(), false) {
                return false;
            }
            tx.send(Completion::WindowResult {
                target,
                mutation,
                result,
            })
            .is_ok()
        }
        Command::BreakWindowLock { target } => match scene.break_window_lock_unrebuilt(target) {
            Ok(()) => publish(scene, cache, tx, StreamReport::default(), false),
            Err(e) => tx
                .send(Completion::Failed(format!("window lock mutation: {e}")))
                .is_ok(),
        },
        Command::RemoveWindowGlass { target } => {
            match scene.remove_window_glass_unrebuilt(target) {
                Ok(()) => publish(scene, cache, tx, StreamReport::default(), false),
                Err(e) => tx
                    .send(Completion::Failed(format!("window glass mutation: {e}")))
                    .is_ok(),
            }
        }
        Command::PickupFloorGlass { target } => match scene.pickup_floor_glass_unrebuilt(target) {
            Ok(()) => publish(scene, cache, tx, StreamReport::default(), false),
            Err(e) => tx
                .send(Completion::Failed(format!(
                    "floor glass pickup mutation: {e}"
                )))
                .is_ok(),
        },
    }
}

/// The loot of a new world's chunks, on the worker that owns them.
struct Filler {
    /// `None` when the distribution tables could not be made: the containers stay away, the world still runs.
    loot: Option<NewChunkLoot>,
    /// What the tables are made of, until they are first needed: a continued game that looks into no corpse has none.
    tables: Option<(PathBuf, NewWorld, Option<Rc<LuaManager>>)>,
    clock: GameTime,
}

impl Filler {
    fn new(root: &std::path::Path, w: NewWorld, lua: Option<Rc<LuaManager>>) -> Self {
        Filler {
            loot: None,
            clock: w.clock.clone(),
            tables: Some((root.to_path_buf(), w, lua)),
        }
    }

    fn load_tables(&mut self, scene: &Scene) {
        let Some((root, w, lua)) = self.tables.take() else {
            return;
        };
        let started = std::time::Instant::now();
        let scripts = scene.state.as_ref().map(|s| s.world.scripts.clone());
        self.loot = match lua.and_then(Rc::into_inner) {
            Some(lua) => NewChunkLoot::from_lua(&root, lua, w.sandbox),
            None => NewChunkLoot::load(&root, &w.cache_dir, w.sandbox, scripts),
        }
        .inspect_err(|e| log::error!("loot tables: {e:#}"))
        .ok();
        log::info!("loot tables in {:.2}s", started.elapsed().as_secs_f64());
    }

    /// Whether a chunk changed.
    fn fill(&mut self, scene: &mut Scene, player: (f32, f32)) -> bool {
        self.load_tables(scene);
        let Some(loot) = &mut self.loot else {
            return false;
        };
        let started = std::time::Instant::now();
        match scene.fill_new_chunks(loot, &self.clock, player) {
            Ok(0) => false,
            Ok(n) => {
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                log::debug!("loot of {n} chunks in {ms:.1}ms");
                true
            }
            Err(e) => {
                log::error!("loot: {e:#}");
                self.loot = None;
                false
            }
        }
    }

    fn save(&self, scene: &mut Scene) {
        if let Err(e) = scene.save_changed_chunks(false) {
            log::error!("{e:#}");
        }
    }
}

/// The loot of a corpse Lua looks into; `Command::Object` then marks it explored and shows it.
fn fill_corpse(filler: &mut Option<Filler>, scene: &mut Scene, cmd: &Command) {
    if let Command::VehicleLoot { loot, reply } = cmd {
        // without tables the answer is empty: the containers stay as the vehicle's script made them
        let filled = filler.as_mut().and_then(|f| {
            f.load_tables(scene);
            let made = scene.fill_vehicle(loot, f.loot.as_mut()?, &f.clock);
            made.inspect_err(|e| log::error!("{e:#}")).ok()
        });
        let _ = reply.send(filled.unwrap_or_default());
        return;
    }
    let Command::Object(WorldRequest::FillCorpse { at, place }) = cmd else {
        return;
    };
    let filler = filler.as_mut().and_then(|f| {
        f.load_tables(scene);
        Some((f.loot.as_mut()?, &f.clock))
    });
    let Some((loot, clock)) = filler else {
        log::warn!("no loot tables: the corpse at {at:?} has only what it wore");
        return;
    };
    if let Err(e) = scene.fill_corpse(*at, *place, loot, clock) {
        log::error!("the loot of the corpse at {at:?}: {e}");
    }
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
fn run_worker(
    root: PathBuf,
    save: Option<PathBuf>,
    player: (f32, f32),
    radius: i32,
    persist_worldgen: bool,
    requests: Receiver<Command>,
    completions: SyncSender<Completion>,
    shared: Option<SharedDecodedPages>,
    metadata: Option<SharedWorldMetadata>,
    menu: Option<MenuWorld>,
    new_world: Option<NewWorld>,
) {
    // The original WorldStreamer keeps a persistent loader and RNG. Do not move the
    // Rc-backed WorldGenRuntime through a channel or reinitialize it per job.
    let started = std::time::Instant::now();
    // one Lua state for WorldGen and the loot tables: each would run the whole shared and server Lua
    let scripts = menu.as_ref().and_then(|m| m.scripts.clone());
    let lua = new_world
        .as_ref()
        .filter(|_| persist_worldgen && scripts.is_some())
        .and_then(|w| {
            LootTables::lua_state(&root, &w.cache_dir, scripts)
                .inspect_err(|e| log::error!("the Lua of the loot tables: {e}"))
                .ok()
        })
        .map(Rc::new);
    log::info!(
        "load timing: shared and server Lua {:.2}s",
        started.elapsed().as_secs_f64()
    );
    let erosion = new_world.as_ref().map(|w| ErosionStart {
        sandbox: w.sandbox.clone(),
        clock: w.clock.clone(),
        lua: lua.clone(),
    });
    let mut scene = match load_streaming_with_menu(
        &root,
        save.as_deref(),
        player.0,
        player.1,
        radius,
        persist_worldgen,
        shared,
        metadata,
        menu,
        erosion,
    ) {
        Ok(scene) => scene,
        Err(e) => {
            let _ = completions.send(Completion::Failed(format!(
                "World Streamer initialization: {e}"
            )));
            return;
        }
    };
    log::info!(
        "World Streamer ready in {:.2}s",
        started.elapsed().as_secs_f32()
    );
    // a new world's containers are full in the first snapshot: the original loads its chunks before "click to start"
    let mut filler = new_world.map(|w| Filler::new(&root, w, lua));
    let stage = std::time::Instant::now();
    if let Some(f) = filler.as_mut().filter(|_| persist_worldgen) {
        if f.fill(&mut scene, player) {
            f.save(&mut scene);
        }
    }
    log::info!(
        "load timing: containers filled and chunks saved {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    // The two independently constructed initial atlases need not have the same
    // shelf-packing ties. Publish the worker's atlas before accepting its UVs.
    let mut cache = StreamSnapshotCache::default();
    if !publish(
        &mut scene,
        &mut cache,
        &completions,
        StreamReport {
            atlas_changed: true,
            ..Default::default()
        },
        true,
    ) {
        return;
    }

    let mut target: Option<(f32, f32)> = None;
    let mut previous = player;
    let mut priority = None;
    let mut changed = false;
    loop {
        if target.is_none() {
            let Ok(cmd) = requests.recv() else {
                return;
            };
            if let (Some(f), Command::Clock { clock }) = (&mut filler, &cmd) {
                f.clock = (**clock).clone();
            }
            fill_corpse(&mut filler, &mut scene, &cmd);
            if !handle_command(
                &mut scene,
                &mut cache,
                cmd,
                &completions,
                &mut target,
                &mut previous,
                &mut priority,
                &mut changed,
            ) {
                return;
            }
        }
        // Preserve door events and the latest movement request. Old destinations
        // are abandoned at batch boundaries rather than filling an unbounded job queue.
        while let Ok(cmd) = requests.try_recv() {
            if let (Some(f), Command::Clock { clock }) = (&mut filler, &cmd) {
                f.clock = (**clock).clone();
            }
            fill_corpse(&mut filler, &mut scene, &cmd);
            if !handle_command(
                &mut scene,
                &mut cache,
                cmd,
                &completions,
                &mut target,
                &mut previous,
                &mut priority,
                &mut changed,
            ) {
                return;
            }
        }
        // with the pictures of what was built, if they are new
        if std::mem::take(&mut changed)
            && !publish(
                &mut scene,
                &mut cache,
                &completions,
                StreamReport::default(),
                true,
            )
        {
            return;
        }
        let Some((x, y)) = target else {
            continue;
        };
        let batch_start = std::time::Instant::now();
        let t = zomboid_engine::perf::span("map streaming: load chunks");
        // WorldStreamer.threadLoop processes one pending chunk per iteration; here a few, for one publication.
        // Rendering integrates a variable number of completed chunks independently.
        match scene.stream_around_budget_projected_priority(
            x,
            y,
            previous.0,
            previous.1,
            CHUNKS_PER_PUBLICATION,
            priority,
        ) {
            Ok(Some(report)) => {
                if priority.is_some_and(|(wx, wy)| scene.stream_chunk_resident(wx, wy)) {
                    priority = None;
                }
                if let Some(f) = filler.as_mut().filter(|_| persist_worldgen) {
                    let filled = f.fill(&mut scene, (x, y));
                    // what is new and what the erosion changed is written at once: the session reads the chunks from
                    // their files, and the crash on a new road waits for that while the player drives to it
                    if filled || report.unloaded > 0 || report.eroded > 0 {
                        f.save(&mut scene);
                    }
                }
                log::debug!(
                    "World Streamer prepared {} chunks in {:.1}ms",
                    report.loaded,
                    batch_start.elapsed().as_secs_f64() * 1000.0
                );
                // not the wait for the window to take them
                drop(t);
                if !publish(
                    &mut scene,
                    &mut cache,
                    &completions,
                    report,
                    report.atlas_changed,
                ) {
                    return;
                }
            }
            Ok(None) => {
                target = None;
                priority = None;
            }
            Err(e) => {
                if completions
                    .send(Completion::Failed(format!("World Streamer {x},{y}: {e}")))
                    .is_err()
                {
                    return;
                }
                target = None;
            }
        }
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;
    #[test]
    fn java_update_internal_ready_queue_formula() {
        // zombie.iso.IsoChunkMap.updateInternal: if (count != 0)
        // count = 1 + count * 3 / chunkGridWidth.
        assert_eq!(poll_budget(0, 9), 0);
        assert_eq!(poll_budget(1, 9), 1);
        assert_eq!(poll_budget(9, 9), 4);
        assert_eq!(poll_budget(18, 9), 7);
        assert_eq!(poll_budget(25, 5), 16);
    }

    #[test]
    fn bounded_backlog_preserves_fifo_and_poll_quota() {
        let (sender, _requests) = mpsc::channel();
        let (tx, receiver) = mpsc::sync_channel(COMPLETION_BACKLOG);
        let mut streamer = AsyncWorldStreamer {
            sender,
            receiver,
            last_requested: ChunkWindow::for_player(0.0, 0.0, 4).unwrap(),
            last_position: (0.0, 0.0),
            last_urgent: None,
            pending: VecDeque::new(),
            last_clock_hour: None,
        };
        for n in 0..COMPLETION_BACKLOG {
            tx.try_send(Completion::Failed(n.to_string())).ok().unwrap();
        }
        assert!(matches!(
            tx.try_send(Completion::Failed("full".into())),
            Err(mpsc::TrySendError::Full(_))
        ));
        let first = streamer.poll();
        assert_eq!(first.len(), poll_budget(COMPLETION_BACKLOG, 9));
        assert!(matches!(&first[0], Completion::Failed(s) if s == "0"));
        assert!(matches!(&first[1], Completion::Failed(s) if s == "1"));
        for n in COMPLETION_BACKLOG..COMPLETION_BACKLOG * 2 {
            tx.try_send(Completion::Failed(n.to_string())).ok().unwrap();
        }
        let mut received = first;
        while received.len() < COMPLETION_BACKLOG * 2 {
            received.extend(streamer.poll());
            assert!(streamer.pending.len() < COMPLETION_BACKLOG);
        }
        for (n, value) in received.into_iter().enumerate() {
            assert!(matches!(value, Completion::Failed(s) if s == n.to_string()));
        }
        assert!(streamer.poll().is_empty());
    }
}
