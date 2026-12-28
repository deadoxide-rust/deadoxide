//! Host the player's original PZPopMan JNI library in the game's bundled JVM.
//! No game classes or server are opened; the native library reads and writes the
//! save's own `zpop` and `chunkdata` folders, as in the game. Its
//! randomness and wall clock remain native; this is not the deterministic Rust
//! simulation and is not a port of the native C++ implementation.
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAGIC: i32 = 0x505a5031;
const MAX_RECORDS: usize = 10_000_000;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);
/// The host's classes (`tools/population_bridge/build.sh`): the game ships a JRE, without javac.
const CLASSES: [(&str, &[u8]); 3] = [
    (
        "PopulationBridgeMain.class",
        include_bytes!("../../../../tools/population_bridge/classes/PopulationBridgeMain.class"),
    ),
    (
        "zombie/MapCollisionData.class",
        include_bytes!("../../../../tools/population_bridge/classes/zombie/MapCollisionData.class"),
    ),
    (
        "zombie/popman/ZombiePopulationManager.class",
        include_bytes!(
            "../../../../tools/population_bridge/classes/zombie/popman/ZombiePopulationManager.class"
        ),
    ),
];

/// zombie.MapCollisionData.init: map cell and original map collision file.
#[derive(Debug, Clone)]
pub struct MetaCell {
    pub x: i32,
    pub y: i32,
    pub chunkdata_path: PathBuf,
}

/// zombie.MapCollisionData.init: adjusted lot-header intensity for a local 8x8 chunk.
#[derive(Debug, Clone, Copy)]
pub struct MetaChunk {
    pub cell_x: i32,
    pub cell_y: i32,
    pub chunk_x: i32,
    pub chunk_y: i32,
    pub intensity: u8,
}

/// zombie.popman.ZombiePopulationManager.onConfigReloaded and MapCollisionData.init.
/// Default values are SandboxOptions constructor defaults; callers must supply
/// the actual sandbox preset and meta-grid extent for their world.
#[derive(Debug, Clone)]
pub struct PopulationConfig {
    /// The world's save folder, whose `zpop` and `chunkdata` the library reads and `save` writes; without one, a
    /// private folder that is thrown away.
    pub save_dir: Option<PathBuf>,
    /// Core.noSave: the save is read, never written.
    pub no_save: bool,
    pub min_x: i32,
    pub min_y: i32,
    pub width: i32,
    pub height: i32,
    pub game_mode: String,
    pub last_stand: bool,
    pub zombies_disabled: bool,
    pub distribution: i32,
    pub zombies: i32,
    pub population_multiplier: f32,
    pub population_start_multiplier: f32,
    pub population_peak_multiplier: f32,
    pub population_peak_day: i32,
    pub respawn_hours: f32,
    pub respawn_unseen_hours: f32,
    pub respawn_multiplier: f32,
    pub redistribute_hours: f32,
    pub follow_sound_distance: i32,
    pub min_zombies_per_chunk: f32,
    pub max_zombies_per_chunk: f32,
}

impl Default for PopulationConfig {
    fn default() -> Self {
        Self {
            save_dir: None,
            no_save: false,
            min_x: 0,
            min_y: 0,
            width: 0,
            height: 0,
            game_mode: "Sandbox".into(),
            last_stand: false,
            zombies_disabled: false,
            distribution: 1,
            zombies: 4,
            population_multiplier: 0.65,
            population_start_multiplier: 1.0,
            population_peak_multiplier: 1.5,
            population_peak_day: 28,
            respawn_hours: 72.0,
            respawn_unseen_hours: 16.0,
            respawn_multiplier: 0.1,
            redistribute_hours: 12.0,
            follow_sound_distance: 100,
            min_zombies_per_chunk: 0.0,
            max_zombies_per_chunk: 255.0,
        }
    }
}

/// zombie.popman.ZombiePopulationManager.updateMain: exact 33-byte native record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnRecord {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub direction: u8,
    pub descriptor_id: i32,
    pub state: i32,
    pub path_target_x: i32,
    pub path_target_y: i32,
    pub persistent_id: i32,
}

/// zombie.popman.ZombiePopulationManager.packRealZombies.
#[derive(Debug, Clone, Copy)]
pub struct RealZombie {
    pub persistent_id: i32,
    pub state: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn int(w: &mut impl Write, v: i32) -> io::Result<()> {
    w.write_all(&v.to_be_bytes())
}
fn float(w: &mut impl Write, v: f32) -> io::Result<()> {
    w.write_all(&v.to_be_bytes())
}
fn string(w: &mut impl Write, v: &str) -> io::Result<()> {
    length(w, v.len(), 1_048_576)?;
    w.write_all(v.as_bytes())
}
fn length(w: &mut impl Write, n: usize, limit: usize) -> io::Result<()> {
    if n > limit {
        return Err(invalid("population bridge length exceeds protocol limit"));
    }
    int(w, i32::try_from(n).map_err(|_| invalid("length overflow"))?)
}
fn read_int(r: &mut impl Read) -> io::Result<i32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(i32::from_be_bytes(b))
}
fn read_float(r: &mut impl Read) -> io::Result<f32> {
    Ok(f32::from_bits(read_int(r)? as u32))
}
fn read_byte(r: &mut impl Read) -> io::Result<u8> {
    let mut b = [0];
    r.read_exact(&mut b)?;
    Ok(b[0])
}
fn read_record(r: &mut impl Read) -> io::Result<SpawnRecord> {
    Ok(SpawnRecord {
        x: read_float(r)?,
        y: read_float(r)?,
        z: read_float(r)?,
        direction: read_byte(r)?,
        descriptor_id: read_int(r)?,
        state: read_int(r)?,
        path_target_x: read_int(r)?,
        path_target_y: read_int(r)?,
        persistent_id: read_int(r)?,
    })
}
fn write_record(w: &mut impl Write, r: &SpawnRecord, path: bool) -> io::Result<()> {
    float(w, r.x)?;
    float(w, r.y)?;
    float(w, r.z)?;
    w.write_all(&[r.direction])?;
    int(w, r.descriptor_id)?;
    int(w, r.state)?;
    if path {
        int(w, r.path_target_x)?;
        int(w, r.path_target_y)?;
    }
    int(w, r.persistent_id)
}

pub(super) struct PrivateCache(pub(super) PathBuf);

impl PrivateCache {
    pub(super) fn create() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..1024 {
            let path = std::env::temp_dir().join(format!(
                "deadoxide-population-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate population cache",
        ))
    }
}
impl Drop for PrivateCache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn timeout_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "population JNI request deadline exceeded",
    )
}

/// `canonicalize` gives Windows' `\\?\C:\...`, which the JVM's class path does not read.
pub(super) fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(p) if p.as_bytes().get(1) == Some(&b':') => PathBuf::from(p),
        _ => path,
    }
}

pub(super) fn kill_and_reap(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A single watchdog thread can terminate only this bridge's child. It never
/// holds the child mutex during pipe I/O, and uses an absolute request deadline
/// (including write, flush, and response), rather than a timeout per byte.
#[derive(Default)]
struct DeadlineState {
    deadline: Option<Instant>,
    expired: bool,
    stopped: bool,
}

pub(super) struct Watchdog {
    state: Arc<(Mutex<DeadlineState>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    pub(super) fn start(child: Arc<Mutex<Child>>) -> io::Result<Self> {
        let state = Arc::new((Mutex::new(DeadlineState::default()), Condvar::new()));
        let worker_state = Arc::clone(&state);
        let thread = thread::Builder::new()
            .name("pz-population-watchdog".into())
            .spawn(move || {
                let (mutex, wake) = &*worker_state;
                let mut state = lock(mutex);
                loop {
                    if state.stopped {
                        break;
                    }
                    if let Some(deadline) = state.deadline {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            state.deadline = None;
                            state.expired = true;
                            // Publish expiry before terminating; never hold the
                            // state mutex while acquiring the child mutex.
                            drop(state);
                            let _ = lock(&child).kill();
                            state = lock(mutex);
                        } else {
                            state = wake
                                .wait_timeout(state, remaining)
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .0;
                        }
                    } else {
                        state = wake
                            .wait(state)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                    }
                }
            })?;
        Ok(Self {
            state,
            thread: Some(thread),
        })
    }

    pub(super) fn arm(&self, timeout: Duration) -> io::Result<()> {
        let (mutex, wake) = &*self.state;
        let mut state = lock(mutex);
        if state.expired {
            return Err(timeout_error());
        }
        if state.deadline.is_some() {
            return Err(invalid("population bridge request already active"));
        }
        state.deadline = Some(Instant::now() + timeout);
        wake.notify_one();
        Ok(())
    }

    pub(super) fn disarm(&self) -> bool {
        let (mutex, wake) = &*self.state;
        let mut state = lock(mutex);
        if state
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            state.expired = true;
        }
        state.deadline = None;
        wake.notify_one();
        state.expired
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let (mutex, wake) = &*self.state;
        lock(mutex).stopped = true;
        wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Original native population service. Each instance owns a process and an isolated
/// no-save cache. All calls are synchronous and serialized by &mut self.
pub struct PopulationBridge {
    child: Arc<Mutex<Child>>,
    watchdog: Watchdog,
    failed: bool,
    request_time: Duration,
    request_count: u64,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
    _cache: PrivateCache,
}

impl PopulationBridge {
    /// zombie.MapCollisionData.init + zombie.popman.ZombiePopulationManager.init.
    pub fn start(
        game_root: &Path,
        config: &PopulationConfig,
        cells: &[MetaCell],
        chunks: &[MetaChunk],
        outfits: &[String],
        origins: &[[i32; 4]],
    ) -> io::Result<Self> {
        if config.width <= 0
            || config.height <= 0
            || i64::from(config.width) * i64::from(config.height) > 1_000_000
        {
            return Err(invalid("invalid population meta-grid bounds"));
        }
        let game_root = plain(game_root.canonicalize()?);
        let (java, library) = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            (
                game_root.join("jre64/bin/java"),
                game_root.join("natives/libPZPopMan64.so"),
            )
        } else if cfg!(all(windows, target_arch = "x86_64")) {
            (
                game_root.join("jre64/bin/java.exe"),
                game_root.join("PZPopMan64.dll"),
            )
        } else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the population bridge runs on Windows and Linux x86_64 only",
            ));
        };
        if !java.is_file() || !library.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing {} or {}", java.display(), library.display()),
            ));
        }
        let cache = PrivateCache::create()?;
        let classes = cache.0.join("classes");
        fs::create_dir_all(classes.join("zombie/popman"))?;
        for (name, bytes) in CLASSES {
            fs::write(classes.join(name), bytes)?;
        }
        let save_dir = match &config.save_dir {
            Some(dir) => plain(dir.canonicalize()?),
            None => cache.0.join("world"),
        };
        if !config.no_save {
            for folder in ["chunkdata", "zpop"] {
                fs::create_dir_all(save_dir.join(folder))?;
            }
        }
        let mut command = Command::new(java);
        // a small heap: the population lives in the native library
        command
            .args(["--enable-native-access=ALL-UNNAMED", "-Xmx128m"])
            .args(["-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1"])
            .arg("-cp")
            .arg(&classes)
            .arg("PopulationBridgeMain")
            .arg(library)
            .current_dir(&cache.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console pops up over a client that has none
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("population bridge pipes unavailable"));
        };
        let child = Arc::new(Mutex::new(child));
        let watchdog = match Watchdog::start(Arc::clone(&child)) {
            Ok(watchdog) => watchdog,
            Err(error) => {
                kill_and_reap(&mut lock(&child));
                return Err(error);
            }
        };
        let mut service = Self {
            child,
            watchdog,
            failed: false,
            request_time: Duration::ZERO,
            request_count: 0,
            input: BufWriter::new(input),
            output: BufReader::new(output),
            _cache: cache,
        };
        service.request(STARTUP_TIMEOUT, |service| {
            service.initialize(
                &game_root, &save_dir, config, cells, chunks, outfits, origins,
            )
        })?;
        Ok(service)
    }

    /// A failed or partially transmitted frame cannot be retried: the JNI
    /// side may already have mutated its population. Poison and reap instead.
    pub fn take_request_timing(&mut self) -> (Duration, u64) {
        (
            std::mem::take(&mut self.request_time),
            std::mem::take(&mut self.request_count),
        )
    }

    fn request<T>(
        &mut self,
        timeout: Duration,
        operation: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "population bridge is terminal after a previous IPC failure",
            ));
        }
        let started = Instant::now();
        self.watchdog.arm(timeout)?;
        let result = operation(self);
        let result = if self.watchdog.disarm() {
            Err(timeout_error())
        } else {
            result
        };
        if result.is_err() {
            self.failed = true;
            kill_and_reap(&mut lock(&self.child));
        }
        self.request_time += started.elapsed();
        self.request_count += 1;
        result
    }

    #[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
    fn initialize(
        &mut self,
        root: &Path,
        save_dir: &Path,
        c: &PopulationConfig,
        cells: &[MetaCell],
        chunks: &[MetaChunk],
        outfits: &[String],
        origins: &[[i32; 4]],
    ) -> io::Result<()> {
        let w = &mut self.input;
        for v in [MAGIC, c.min_x, c.min_y, c.width, c.height] {
            int(w, v)?;
        }
        string(w, &c.game_mode)?;
        let (Some(parent), Some(name)) = (save_dir.parent(), save_dir.file_name()) else {
            return Err(invalid("the save folder has no name"));
        };
        for part in [parent.as_os_str(), name] {
            string(
                w,
                part.to_str()
                    .ok_or_else(|| invalid("the save path is not UTF-8"))?,
            )?;
        }
        w.write_all(&[u8::from(c.last_stand), u8::from(c.no_save)])?;
        int(w, c.distribution)?;
        int(w, c.zombies)?;
        w.write_all(&[u8::from(c.zombies_disabled)])?;
        length(w, cells.len(), 1_000_000)?;
        for cell in cells {
            int(w, cell.x)?;
            int(w, cell.y)?;
            let path = if cell.chunkdata_path.is_absolute() {
                cell.chunkdata_path.clone()
            } else {
                root.join(&cell.chunkdata_path)
            }
            .canonicalize()
            .map(plain)?;
            if !path.is_file() {
                return Err(invalid("population chunkdata path is not a file"));
            }
            string(
                w,
                path.to_str()
                    .ok_or_else(|| invalid("chunkdata path is not UTF-8"))?,
            )?;
        }
        length(w, chunks.len(), 100_000_000)?;
        for chunk in chunks {
            for v in [
                chunk.cell_x,
                chunk.cell_y,
                chunk.chunk_x,
                chunk.chunk_y,
                i32::from(chunk.intensity),
            ] {
                int(w, v)?;
            }
        }
        for v in [
            c.population_multiplier,
            c.population_start_multiplier,
            c.population_peak_multiplier,
        ] {
            float(w, v)?;
        }
        int(w, c.population_peak_day)?;
        for v in [
            c.respawn_hours,
            c.respawn_unseen_hours,
            c.respawn_multiplier,
            c.redistribute_hours,
        ] {
            float(w, v)?;
        }
        int(w, c.follow_sound_distance)?;
        float(w, c.min_zombies_per_chunk)?;
        float(w, c.max_zombies_per_chunk)?;
        length(w, outfits.len(), 100_000)?;
        for outfit in outfits {
            string(w, &outfit.to_lowercase())?;
        }
        length(w, origins.len(), 100_000)?;
        for rect in origins {
            for v in rect {
                int(w, *v)?;
            }
        }
        w.flush()?;
        if read_int(&mut self.output)? != MAGIC {
            return Err(invalid(
                "population bridge initialization response mismatch",
            ));
        }
        Ok(())
    }

    fn send(
        &mut self,
        opcode: u8,
        f: impl FnOnce(&mut BufWriter<ChildStdin>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.input.write_all(&[opcode])?;
        f(&mut self.input)?;
        self.input.flush()
    }
    fn ack(&mut self) -> io::Result<()> {
        if read_byte(&mut self.output)? == 0 {
            Ok(())
        } else {
            Err(invalid("population bridge response mismatch"))
        }
    }
    fn call(
        &mut self,
        opcode: u8,
        f: impl FnOnce(&mut BufWriter<ChildStdin>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.request(REQUEST_TIMEOUT, |service| {
            service.send(opcode, f)?;
            service.ack()
        })
    }
    /// zombie.popman.ZombiePopulationManager.addChunkToWorld/removeChunkFromWorld.
    pub fn load_chunk(&mut self, x: i32, y: i32, loaded: bool) -> io::Result<()> {
        self.call(1, |w| {
            int(w, x)?;
            int(w, y)?;
            w.write_all(&[u8::from(loaded)])
        })
    }
    /// zombie.MapCollisionData.addChunkToWorld: 64 native ground-level flag bytes.
    pub fn collision_chunk(&mut self, x: i32, y: i32, bits: &[u8; 64]) -> io::Result<()> {
        self.call(2, |w| {
            int(w, x)?;
            int(w, y)?;
            w.write_all(bits)
        })
    }
    /// zombie.popman.LoadedAreas: rectangles in chunk coordinates.
    pub fn loaded_areas(&mut self, rects: &[[i32; 4]]) -> io::Result<()> {
        if rects.len() > 64
            || rects
                .iter()
                .any(|r| !(1..=128).contains(&r[2]) || !(1..=128).contains(&r[3]))
        {
            return Err(invalid("invalid loaded areas"));
        }
        self.call(3, |w| {
            length(w, rects.len(), 64)?;
            for rect in rects {
                for v in rect {
                    int(w, *v)?;
                }
            }
            Ok(())
        })
    }
    /// zombie.gameStates.IngameState.updateInternal: one main pass, with a
    /// collision/population worker pass when the original 100ms cadence and
    /// native wait predicates permit it. Results arrive on a subsequent call.
    /// Worker execution remains synchronous, sampled at client tick boundaries.
    pub fn tick(&mut self, multiplier: f32, world_age_hours: f64) -> io::Result<Vec<SpawnRecord>> {
        self.pump(4, multiplier, world_age_hours)
    }
    /// zombie.MapCollisionData.startGame: initial main/collision/worker/main
    /// pump. Call once after publishing the initial loaded chunks and areas.
    pub fn start_game(
        &mut self,
        multiplier: f32,
        world_age_hours: f64,
    ) -> io::Result<Vec<SpawnRecord>> {
        self.pump(12, multiplier, world_age_hours)
    }
    fn pump(
        &mut self,
        opcode: u8,
        multiplier: f32,
        world_age_hours: f64,
    ) -> io::Result<Vec<SpawnRecord>> {
        self.request(
            if opcode == 12 {
                STARTUP_TIMEOUT
            } else {
                REQUEST_TIMEOUT
            },
            |service| {
                service.send(opcode, |w| {
                    float(w, multiplier)?;
                    w.write_all(&world_age_hours.to_be_bytes())
                })?;
                let n = usize::try_from(read_int(&mut service.output)?)
                    .map_err(|_| invalid("negative native spawn count"))?;
                if n > MAX_RECORDS {
                    return Err(invalid("native spawn count exceeds protocol limit"));
                }
                let mut records = Vec::with_capacity(n);
                for _ in 0..n {
                    records.push(read_record(&mut service.output)?);
                }
                service.ack()?;
                Ok(records)
            },
        )
    }
    /// zombie.popman.ZombiePopulationManager.registerZombie.
    pub fn register_zombie(&mut self, r: &SpawnRecord) -> io::Result<i32> {
        self.request(REQUEST_TIMEOUT, |service| {
            service.send(5, |w| write_record(w, r, false))?;
            let id = read_int(&mut service.output)?;
            service.ack()?;
            Ok(id)
        })
    }
    /// zombie.popman.ZombiePopulationManager.releaseZombie.
    pub fn release_zombie(&mut self, id: i32) -> io::Result<()> {
        self.call(6, |w| int(w, id))
    }
    /// zombie.popman.ZombiePopulationManager.removeChunkFromWorld: return virtual record.
    pub fn add_zombie(&mut self, r: &SpawnRecord) -> io::Result<()> {
        self.call(7, |w| write_record(w, r, true))
    }
    /// zombie.popman.ZombiePopulationManager.updateRealZombies.
    pub fn update_real_zombies(&mut self, records: &[RealZombie]) -> io::Result<()> {
        if records.len() > 1_000_000 {
            return Err(invalid("too many real zombies"));
        }
        self.call(8, |w| {
            length(w, records.len(), 1_000_000)?;
            for r in records {
                int(w, r.persistent_id)?;
                int(w, r.state)?;
            }
            for r in records {
                float(w, r.x)?;
                float(w, r.y)?;
                float(w, r.z)?;
            }
            Ok(())
        })
    }
    /// zombie.popman.ZombiePopulationManager.n_worldSound.
    pub fn world_sound(&mut self, x: i32, y: i32, radius: i32, volume: i32) -> io::Result<()> {
        self.call(9, |w| {
            for v in [x, y, radius, volume] {
                int(w, v)?;
            }
            Ok(())
        })
    }
    /// zombie.popman.ZombiePopulationManager.n_aggroTarget.
    pub fn aggro_target(&mut self, id: i32, x: i32, y: i32) -> io::Result<()> {
        self.call(10, |w| {
            for v in [id, x, y] {
                int(w, v)?;
            }
            Ok(())
        })
    }
    /// zombie.MapCollisionData.squareChanged: one ground-level collision update.
    pub fn collision_square(&mut self, x: i32, y: i32, bits: u8) -> io::Result<()> {
        self.call(11, |w| {
            int(w, x)?;
            int(w, y)?;
            w.write_all(&[bits])
        })
    }
}

impl PopulationBridge {
    /// zombie.MapCollisionData.save after ZombiePopulationManager.updateRealZombies: `chunkdata` and `zpop`.
    pub fn save(&mut self) -> io::Result<()> {
        self.call(13, |_| Ok(()))
    }
}

impl Drop for PopulationBridge {
    fn drop(&mut self) {
        if !self.failed {
            let _ = self.request(SHUTDOWN_TIMEOUT, |service| {
                service.input.write_all(&[0])?;
                service.input.flush()?;
                // Do not hold the child mutex during sleep: the watchdog may
                // need it to interrupt a stuck native n_stop call.
                let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
                loop {
                    if let Some(status) = lock(&service.child).try_wait()? {
                        return if status.success() {
                            Ok(())
                        } else {
                            Err(io::Error::other(format!(
                                "population bridge shutdown: {status}"
                            )))
                        };
                    }
                    if Instant::now() >= deadline {
                        return Err(timeout_error());
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            });
        }
        kill_and_reap(&mut lock(&self.child));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod transport_tests {
    use super::*;

    fn fake_bridge(script: &str) -> io::Result<PopulationBridge> {
        let cache = PrivateCache::create()?;
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(script)
            .current_dir(&cache.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| invalid("missing test stdin"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| invalid("missing test stdout"))?;
        let child = Arc::new(Mutex::new(child));
        let watchdog = Watchdog::start(Arc::clone(&child))?;
        Ok(PopulationBridge {
            child,
            watchdog,
            failed: false,
            request_time: Duration::ZERO,
            request_count: 0,
            input: BufWriter::new(input),
            output: BufReader::new(output),
            _cache: cache,
        })
    }

    #[test]
    fn stuck_read_is_timed_out_and_terminal() -> io::Result<()> {
        let mut bridge = fake_bridge("exec sleep 60")?;
        let result = bridge.request(Duration::from_millis(80), |service| {
            read_byte(&mut service.output)
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(lock(&bridge.child).try_wait()?.is_some());
        assert_eq!(
            bridge.load_chunk(0, 0, true).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        Ok(())
    }

    #[test]
    fn stuck_write_is_timed_out_and_terminal() -> io::Result<()> {
        let mut bridge = fake_bridge("exec sleep 60")?;
        let bytes = vec![0; 1024 * 1024];
        let result = bridge.request(Duration::from_millis(80), |service| {
            service.input.write_all(&bytes)
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(lock(&bridge.child).try_wait()?.is_some());
        Ok(())
    }

    #[test]
    fn normal_drop_sends_shutdown_opcode_and_reaps() -> io::Result<()> {
        let bridge = fake_bridge("dd bs=1 count=1 of=shutdown.bin 2>/dev/null; test \"$(od -An -t u1 shutdown.bin | tr -d ' ')\" = 0")?;
        let child = Arc::clone(&bridge.child);
        drop(bridge);
        assert!(lock(&child)
            .try_wait()?
            .is_some_and(|status| status.success()));
        Ok(())
    }

    #[test]
    fn stuck_shutdown_is_killed_and_reaped() -> io::Result<()> {
        let bridge = fake_bridge("exec sleep 60")?;
        let child = Arc::clone(&bridge.child);
        drop(bridge);
        assert!(lock(&child)
            .try_wait()?
            .is_some_and(|status| !status.success()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn embedded_classes_are_current() {
        let mut hash = Sha256::new();
        for source in [
            include_str!("../../../../tools/population_bridge/PopulationBridgeMain.java"),
            include_str!("../../../../tools/population_bridge/zombie/MapCollisionData.java"),
            include_str!(
                "../../../../tools/population_bridge/zombie/popman/ZombiePopulationManager.java"
            ),
        ] {
            hash.update(source.replace('\r', ""));
        }
        let built = include_str!("../../../../tools/population_bridge/classes/sources.sha256");
        assert_eq!(
            format!("{:x}", hash.finalize()),
            built.trim(),
            "run sh tools/population_bridge/build.sh"
        );
    }

    /// The installed library: an empty one-cell world starts, ticks, writes its save and leaves no process or folder.
    #[test]
    fn original_library_runs_and_shuts_down() -> io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        if !root.join("projectzomboid.jar").is_file() {
            return Ok(());
        }
        let config = PopulationConfig {
            min_x: 32,
            min_y: 45,
            width: 1,
            height: 1,
            ..Default::default()
        };
        let chunk = MetaChunk {
            cell_x: 32,
            cell_y: 45,
            chunk_x: 3,
            chunk_y: 4,
            intensity: 255,
        };
        let mut bridge = PopulationBridge::start(&root, &config, &[], &[chunk], &[], &[])?;
        bridge.load_chunk(32 * 32 + 3, 45 * 32 + 4, true)?;
        bridge.loaded_areas(&[[32 * 32 + 3, 45 * 32 + 4, 1, 1]])?;
        let records = bridge.start_game(1.0, 0.0)?;
        assert!(records
            .iter()
            .all(|r| (8216.0..8224.0).contains(&r.x) && (11552.0..11560.0).contains(&r.y)));
        bridge.save()?;
        let (child, cache) = (Arc::clone(&bridge.child), bridge._cache.0.clone());
        assert!(cache.join("world/zpop/zpop_ids.bin").is_file());
        drop(bridge);
        assert!(lock(&child).try_wait()?.is_some_and(|s| s.success()));
        assert!(!cache.exists());
        Ok(())
    }
}
