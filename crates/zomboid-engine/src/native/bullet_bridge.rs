//! zombie.core.physics.Bullet: the player's own PZBullet library, run in the game's bundled JVM (as `population_bridge`
//! does with PZPopMan). The host is `tools/bullet_bridge`, our own sources; no game class is opened. Commands go one
//! way and in order; only `read`, the constraint commands and those of the ragdolls and the ballistics that give something
//! back wait, so a frame costs one round trip plus one for each ragdoll that moves.
//! Deviation: `Bullet.onVehicleConstraintImpulse` runs inside the step in the original (a tow that breaks lets go
//! there); here the impulses of a frame come back with `read`, after its last sub-step.
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::population_bridge::{kill_and_reap, lock, plain, PrivateCache, Watchdog};

const MAGIC: i32 = 0x505a_4231;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

macro_rules! class {
    ($path:literal) => {
        (
            $path,
            include_bytes!(concat!("../../../../tools/bullet_bridge/classes/", $path)) as &[u8],
        )
    };
}
/// The host's classes (`tools/bullet_bridge/build.sh`): the game ships a JRE, without javac.
const CLASSES: [(&str, &[u8]); 4] = [
    class!("BulletBridgeMain.class"),
    class!("zombie/core/physics/Bullet.class"),
    class!("zombie/core/skinnedmodel/model/SkeletonBone.class"),
    class!("zombie/debug/DebugLog.class"),
];

/// One vehicle of `Bullet.getVehiclePhysics`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehiclePhysics {
    pub id: i32,
    pub origin: [f32; 3],
    /// x, y, z, w
    pub rotation: [f32; 4],
    pub velocity: [f32; 3],
    pub speed: f32,
    pub is_collide: f32,
    /// steering, rotation, skidInfo, suspensionLength
    pub wheels: Vec<[f32; 4]>,
}

/// The arguments of `Bullet.onVehicleConstraintImpulse`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstraintImpulse {
    pub id: i32,
    pub vehicle_a: i32,
    pub vehicle_b: i32,
    pub impulse: f32,
}

/// The bones of `SkeletonBone.all()` and the parts of a ragdoll's body.
pub const RAGDOLL_BONES: usize = 35;
pub const RAGDOLL_PARTS: usize = 11;

/// The answer of `Bullet.simulateRagdollWithRigidBodyOutput`, with the `Bullet.getRagdollSimulationState` after it.
#[derive(Clone, Debug, PartialEq)]
pub struct RagdollOutput {
    /// The number of bones the library filled
    pub bones: i32,
    /// Per bone the local position and the rotation (x, y, z, w)
    pub skeleton: [f32; RAGDOLL_BONES * 7],
    /// The same per rigid body
    pub bodies: [f32; RAGDOLL_PARTS * 7],
    pub state: i32,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// The arguments of a command: Java's DataOutput order (big-endian).
#[derive(Default)]
struct Args(Vec<u8>);

impl Args {
    fn i(mut self, v: i32) -> Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    fn b(mut self, v: bool) -> Self {
        self.0.push(u8::from(v));
        self
    }
    fn f(mut self, v: &[f32]) -> Self {
        for v in v {
            self.0.extend(v.to_be_bytes());
        }
        self
    }
    fn bytes(self, v: &[u8]) -> Self {
        let mut a = self.i(v.len() as i32);
        a.0.extend(v);
        a
    }
    fn floats(self, v: &[f32]) -> Self {
        self.i(v.len() as i32).f(v)
    }
}

pub struct BulletBridge {
    child: Arc<Mutex<Child>>,
    watchdog: Watchdog,
    failed: bool,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
    _cache: PrivateCache,
}

impl BulletBridge {
    /// zombie.core.physics.Bullet.init: loads the library and runs `initPZBullet`.
    pub fn start(game_root: &Path) -> io::Result<Self> {
        let game_root = plain(game_root.canonicalize()?);
        let (java, library) = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            ("jre64/bin/java", "natives/libPZBullet64.so")
        } else if cfg!(all(windows, target_arch = "x86_64")) {
            ("jre64/bin/java.exe", "PZBullet64.dll")
        } else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the physics bridge runs on Windows and Linux x86_64 only",
            ));
        };
        let (java, library) = (game_root.join(java), game_root.join(library));
        for file in [&java, &library] {
            if !file.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("missing {}", file.display()),
                ));
            }
        }
        let cache = PrivateCache::create()?;
        let classes = cache.0.join("classes");
        for (name, bytes) in CLASSES {
            let file = classes.join(name);
            if let Some(dir) = file.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(file, bytes)?;
        }
        let mut command = Command::new(java);
        command
            .args(["--enable-native-access=ALL-UNNAMED", "-Xmx64m"])
            .args(["-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1"])
            .arg("-cp")
            .arg(&classes)
            .arg("BulletBridgeMain")
            .arg(library)
            .current_dir(&cache.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            kill_and_reap(&mut child);
            return Err(io::Error::other("physics bridge pipes unavailable"));
        };
        let child = Arc::new(Mutex::new(child));
        let watchdog = match Watchdog::start(Arc::clone(&child)) {
            Ok(watchdog) => watchdog,
            Err(error) => {
                kill_and_reap(&mut lock(&child));
                return Err(error);
            }
        };
        let mut bridge = Self {
            child,
            watchdog,
            failed: false,
            input: BufWriter::with_capacity(1 << 16, input),
            output: BufReader::new(output),
            _cache: cache,
        };
        bridge.request(STARTUP_TIMEOUT, |b| {
            if b.read_int()? == MAGIC {
                Ok(())
            } else {
                Err(invalid("physics bridge start response mismatch"))
            }
        })?;
        Ok(bridge)
    }

    /// A frame that failed cannot be sent again (the library may have stepped): the bridge ends there.
    fn request<T>(
        &mut self,
        timeout: Duration,
        operation: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the physics bridge ended after an earlier failure",
            ));
        }
        self.watchdog.arm(timeout)?;
        let result = operation(self);
        let result = if self.watchdog.disarm() {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the physics library did not answer in time",
            ))
        } else {
            result
        };
        if result.is_err() {
            self.failed = true;
            kill_and_reap(&mut lock(&self.child));
        }
        result
    }

    fn read_int(&mut self) -> io::Result<i32> {
        let mut b = [0; 4];
        self.output.read_exact(&mut b)?;
        Ok(i32::from_be_bytes(b))
    }
    fn read_floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = f32::from_bits(self.read_int()? as u32);
        }
        Ok(out)
    }

    fn send(&mut self, op: u8, args: Args) -> io::Result<()> {
        self.request(REQUEST_TIMEOUT, |b| {
            b.input.write_all(&[op])?;
            b.input.write_all(&args.0)
        })
    }
    fn ask(&mut self, op: u8, args: Args) -> io::Result<i32> {
        self.request(REQUEST_TIMEOUT, |b| {
            b.input.write_all(&[op])?;
            b.input.write_all(&args.0)?;
            b.input.flush()?;
            b.read_int()
        })
    }

    /// Bullet.initWorld: the meta grid's bounds in cells, the world offset in squares.
    pub fn init_world(&mut self, bounds: [i32; 4], offset: [i32; 2]) -> io::Result<()> {
        let args = bounds.iter().chain(&offset);
        self.send(1, args.fold(Args::default(), |a, v| a.i(*v)))
    }
    pub fn destroy_world(&mut self) -> io::Result<()> {
        self.send(30, Args::default())
    }
    /// Bullet.activateChunkMap: the chunk map's lowest chunk and its width.
    pub fn activate_chunk_map(&mut self, player: i32, wx: i32, wy: i32, w: i32) -> io::Result<()> {
        self.send(2, Args::default().i(player).i(wx).i(wy).i(w))
    }
    /// Bullet.scrollChunkMapLeft (0), Right (1), Up (2) and Down (3).
    pub fn scroll_chunk_map(&mut self, player: i32, direction: i32) -> io::Result<()> {
        self.send(3, Args::default().i(player).i(direction))
    }
    pub fn set_chunk_min_max_level(
        &mut self,
        wx: i32,
        wy: i32,
        min: i32,
        max: i32,
    ) -> io::Result<()> {
        self.send(29, Args::default().i(wx).i(wy).i(min).i(max))
    }
    /// IsoChunkLevel.physicsCheck = true: `command` is what Bullet.beginUpdateChunk, updateChunk and endUpdateChunk
    /// would send for the level, which the host keeps until the library asks for it.
    pub fn level_changed(
        &mut self,
        wx: i32,
        wy: i32,
        level: i32,
        command: &[u8],
    ) -> io::Result<()> {
        self.send(8, Args::default().i(wx).i(wy).i(level).bytes(command))
    }
    pub fn clear_physics_meshes(&mut self) -> io::Result<()> {
        self.send(4, Args::default())
    }
    pub fn define_physics_mesh(
        &mut self,
        id: i32,
        compound: bool,
        points: &[f32],
    ) -> io::Result<()> {
        self.send(5, Args::default().i(id).b(compound).floats(points))
    }
    pub fn define_vehicle_physics_mesh(
        &mut self,
        script: &str,
        shape: i32,
        points: &[f32],
    ) -> io::Result<()> {
        let args = Args::default().bytes(script.as_bytes());
        self.send(6, args.i(shape).floats(points))
    }
    pub fn define_vehicle_script(&mut self, name: &str, params: &[f32]) -> io::Result<()> {
        self.send(7, Args::default().bytes(name.as_bytes()).floats(params))
    }
    pub fn add_vehicle(
        &mut self,
        id: i32,
        origin: [f32; 3],
        rotation: [f32; 4],
        script: &str,
    ) -> io::Result<()> {
        let args = Args::default().i(id).f(&origin).f(&rotation);
        self.send(9, args.bytes(script.as_bytes()))
    }
    pub fn remove_vehicle(&mut self, id: i32) -> io::Result<()> {
        self.send(10, Args::default().i(id))
    }
    pub fn control_vehicle(
        &mut self,
        id: i32,
        engine_force: f32,
        brake: f32,
        steering: f32,
    ) -> io::Result<()> {
        let args = Args::default().i(id);
        self.send(11, args.f(&[engine_force, brake, steering]))
    }
    pub fn set_vehicle_active(&mut self, id: i32, active: bool) -> io::Result<()> {
        self.send(12, Args::default().i(id).b(active))
    }
    pub fn set_vehicle_static(&mut self, id: i32, is_static: bool) -> io::Result<()> {
        self.send(13, Args::default().i(id).b(is_static))
    }
    pub fn apply_central_force(&mut self, id: i32, force: [f32; 3]) -> io::Result<()> {
        self.send(14, Args::default().i(id).f(&force))
    }
    pub fn apply_torque(&mut self, id: i32, torque: [f32; 3]) -> io::Result<()> {
        self.send(15, Args::default().i(id).f(&torque))
    }
    pub fn teleport_vehicle(
        &mut self,
        id: i32,
        origin: [f32; 3],
        rotation: [f32; 4],
    ) -> io::Result<()> {
        self.send(16, Args::default().i(id).f(&origin).f(&rotation))
    }
    pub fn set_tire_inflation(&mut self, id: i32, wheel: i32, inflation: f32) -> io::Result<()> {
        self.send(17, Args::default().i(id).i(wheel).f(&[inflation]))
    }
    pub fn set_tire_removed(&mut self, id: i32, wheel: i32, removed: bool) -> io::Result<()> {
        self.send(18, Args::default().i(id).i(wheel).b(removed))
    }
    pub fn set_vehicle_params(&mut self, id: i32, params: &[f32]) -> io::Result<()> {
        self.send(19, Args::default().i(id).floats(params))
    }
    pub fn set_vehicle_mass(&mut self, id: i32, mass: f32) -> io::Result<()> {
        self.send(20, Args::default().i(id).f(&[mass]))
    }
    pub fn set_vehicle_velocity_multiplier(
        &mut self,
        id: i32,
        max_speed: f32,
        multiplier: f32,
    ) -> io::Result<()> {
        self.send(21, Args::default().i(id).f(&[max_speed, multiplier]))
    }
    pub fn add_point_constraint(&mut self, a: i32, b: i32, points: [f32; 6]) -> io::Result<i32> {
        self.ask(22, Args::default().i(a).i(b).f(&points))
    }
    pub fn add_6dof_constraint(&mut self, a: i32, b: i32, params: [f32; 18]) -> io::Result<i32> {
        self.ask(23, Args::default().i(a).i(b).f(&params))
    }
    /// The two points, then the length.
    pub fn add_rope_constraint(&mut self, a: i32, b: i32, params: [f32; 7]) -> io::Result<i32> {
        self.ask(24, Args::default().i(a).i(b).f(&params))
    }
    pub fn set_constraint_erp(&mut self, id: i32, erp: f32, axis: i32) -> io::Result<()> {
        self.send(25, Args::default().i(id).f(&[erp]).i(axis))
    }
    pub fn remove_constraint(&mut self, id: i32) -> io::Result<()> {
        self.send(26, Args::default().i(id))
    }
    /// Bullet.stepSimulation(0.01F, 0, 0.0F)
    pub fn step(&mut self) -> io::Result<()> {
        self.send(27, Args::default())
    }

    /// Bullet.defineRagdollBodyDynamics, defineRagdollConstraints, defineRagdollAnchors and defineRagdollBodyPartInfo
    /// (8, 22, 5 and 10 values per entry).
    pub fn define_ragdoll_body_dynamics(&mut self, params: &[f32], live: bool) -> io::Result<()> {
        self.send(44, Args::default().floats(params).b(live))
    }
    pub fn define_ragdoll_constraints(&mut self, params: &[f32], live: bool) -> io::Result<()> {
        self.send(45, Args::default().floats(params).b(live))
    }
    pub fn define_ragdoll_anchors(&mut self, params: &[f32], live: bool) -> io::Result<()> {
        self.send(46, Args::default().floats(params).b(live))
    }
    pub fn define_ragdoll_body_part_info(&mut self, params: &[f32], live: bool) -> io::Result<()> {
        self.send(47, Args::default().floats(params).b(live))
    }
    pub fn initialize_ragdoll_pose(
        &mut self,
        bones: &[f32; RAGDOLL_BONES * 7],
        local_rotation: [f32; 4],
    ) -> io::Result<()> {
        let args = Args::default().i(RAGDOLL_BONES as i32).floats(bones);
        self.send(31, args.f(&local_rotation))
    }
    /// RagdollBuilder's array: 7 ints per bone long, the first `RAGDOLL_BONES` of them the bones' parents, the rest 0.
    pub fn initialize_ragdoll_skeleton(&mut self, hierarchy: &[i32]) -> io::Result<()> {
        let args = Args::default().i(RAGDOLL_BONES as i32);
        let args = args.i(hierarchy.len() as i32);
        self.send(32, hierarchy.iter().fold(args, |a, v| a.i(*v)))
    }
    pub fn add_ragdoll(&mut self, id: i32, at: [f32; 3], rotation: [f32; 4]) -> io::Result<()> {
        self.send(33, Args::default().i(id).f(&at).f(&rotation))
    }
    pub fn remove_ragdoll(&mut self, id: i32) -> io::Result<()> {
        self.send(34, Args::default().i(id))
    }
    pub fn simulate_ragdoll(&mut self, id: i32) -> io::Result<RagdollOutput> {
        self.request(REQUEST_TIMEOUT, |b| {
            b.input.write_all(&[35])?;
            b.input.write_all(&Args::default().i(id).0)?;
            b.input.flush()?;
            Ok(RagdollOutput {
                bones: b.read_int()?,
                skeleton: b.read_floats()?,
                bodies: b.read_floats()?,
                state: b.read_int()?,
            })
        })
    }
    pub fn get_ragdoll_simulation_state(&mut self, id: i32) -> io::Result<i32> {
        self.ask(36, Args::default().i(id))
    }
    pub fn set_ragdoll_local_transform_rotation(
        &mut self,
        id: i32,
        rotation: [f32; 4],
    ) -> io::Result<()> {
        self.send(37, Args::default().i(id).f(&rotation))
    }
    pub fn update_ragdoll(&mut self, id: i32, at: [f32; 3], rotation: [f32; 4]) -> io::Result<()> {
        self.send(38, Args::default().i(id).f(&at).f(&rotation))
    }
    pub fn update_ragdoll_skeleton_transforms(
        &mut self,
        id: i32,
        bones: &[f32; RAGDOLL_BONES * 7],
    ) -> io::Result<()> {
        let args = Args::default().i(id).i(RAGDOLL_BONES as i32);
        self.send(39, args.floats(bones))
    }
    pub fn update_ragdoll_skeleton_previous_transforms(
        &mut self,
        id: i32,
        seconds: f32,
        velocities: &[f32; RAGDOLL_BONES * 7],
    ) -> io::Result<()> {
        let args = Args::default().i(id).i(RAGDOLL_BONES as i32);
        self.send(40, args.f(&[seconds]).floats(velocities))
    }
    pub fn set_ragdoll_active(&mut self, id: i32, active: bool) -> io::Result<()> {
        self.send(41, Args::default().i(id).b(active))
    }
    /// Bullet.applyImpulse: the linear impulse, then the angular one.
    pub fn apply_impulse(&mut self, id: i32, part: i32, impulse: [f32; 6]) -> io::Result<()> {
        self.send(42, Args::default().i(id).i(part).floats(&impulse))
    }
    pub fn set_ragdoll_body_dynamics(&mut self, id: i32, params: [f32; 8]) -> io::Result<()> {
        self.send(48, Args::default().i(id).floats(&params))
    }
    pub fn reset_ragdoll_body_dynamics(&mut self, id: i32) -> io::Result<()> {
        self.send(49, Args::default().i(id))
    }
    pub fn set_ballistics_target_adjusting_shape_scale(&mut self, v: [f32; 3]) -> io::Result<()> {
        self.send(50, Args::default().f(&v))
    }

    pub fn update_ballistics(&mut self, id: i32, at: [f32; 3]) -> io::Result<()> {
        self.send(51, Args::default().i(id).f(&at))
    }
    pub fn update_ballistics_muzzle_aim_direction(
        &mut self,
        id: i32,
        direction: [f32; 3],
    ) -> io::Result<()> {
        self.send(52, Args::default().i(id).f(&direction))
    }
    pub fn set_ballistics_range(&mut self, id: i32, range: f32) -> io::Result<()> {
        self.send(54, Args::default().i(id).f(&[range]))
    }
    pub fn remove_ballistics(&mut self, id: i32) -> io::Result<()> {
        self.send(55, Args::default().i(id))
    }
    /// The number of records found and the `N` values the library was given to fill.
    fn ballistics<const N: usize>(&mut self, op: u8, args: Args) -> io::Result<(i32, [f32; N])> {
        self.request(REQUEST_TIMEOUT, |b| {
            b.input.write_all(&[op])?;
            b.input.write_all(&Args::default().i(N as i32).0)?;
            b.input.write_all(&args.0)?;
            b.input.flush()?;
            Ok((b.read_int()?, b.read_floats()?))
        })
    }
    /// Bullet.getBallisticsTargets: records of the target's id and where the shot meets it.
    pub fn get_ballistics_targets<const N: usize>(
        &mut self,
        id: i32,
        range: f32,
        max: i32,
    ) -> io::Result<(i32, [f32; N])> {
        self.ballistics(56, Args::default().i(id).f(&[range]).i(max))
    }
    /// Bullet.getBallisticsTargetsSpreadData: the same records, one per bullet; `cone` is the range, the spread and
    /// the weight of its centre.
    pub fn get_ballistics_targets_spread_data<const N: usize>(
        &mut self,
        id: i32,
        cone: [f32; 3],
        bullets: i32,
        max: i32,
    ) -> io::Result<(i32, [f32; N])> {
        self.ballistics(57, Args::default().i(id).f(&cone).i(bullets).i(max))
    }
    /// Bullet.getBallisticsCameraTargets: the records under the reticle, with the body part after the place.
    pub fn get_ballistics_camera_targets<const N: usize>(
        &mut self,
        id: i32,
        range: f32,
        max: i32,
        parts: bool,
    ) -> io::Result<(i32, [f32; N])> {
        self.ballistics(58, Args::default().i(id).f(&[range]).i(max).b(parts))
    }
    pub fn update_ballistics_aim_reticle_position(
        &mut self,
        id: i32,
        at: [f32; 3],
    ) -> io::Result<()> {
        self.send(59, Args::default().i(id).f(&at))
    }
    pub fn update_ballistics_aim_reticle_quaternion(
        &mut self,
        id: i32,
        rotation: [f32; 4],
    ) -> io::Result<()> {
        self.send(61, Args::default().i(id).f(&rotation))
    }
    pub fn update_ballistics_target_skeleton(
        &mut self,
        id: i32,
        bones: &[f32; RAGDOLL_BONES * 7],
    ) -> io::Result<()> {
        let args = Args::default().i(id).i(RAGDOLL_BONES as i32);
        self.send(63, args.floats(bones))
    }
    pub fn update_ballistics_target(
        &mut self,
        id: i32,
        at: [f32; 3],
        rotation: [f32; 4],
    ) -> io::Result<()> {
        self.send(64, Args::default().i(id).f(&at).f(&rotation).b(false))
    }
    pub fn set_ballistics_target_axis(&mut self, id: i32, axis: [f32; 3]) -> io::Result<()> {
        self.send(65, Args::default().i(id).f(&axis))
    }
    pub fn add_ballistics_target(&mut self, id: i32) -> io::Result<()> {
        self.send(66, Args::default().i(id))
    }
    pub fn remove_ballistics_target(&mut self, id: i32) -> io::Result<()> {
        self.send(67, Args::default().i(id))
    }

    /// Bullet.getVehiclePhysics of every vehicle, and the constraint impulses since the last read.
    pub fn read(&mut self) -> io::Result<(Vec<VehiclePhysics>, Vec<ConstraintImpulse>)> {
        self.request(REQUEST_TIMEOUT, |b| {
            b.input.write_all(&[28])?;
            b.input.flush()?;
            let mut vehicles = Vec::new();
            loop {
                let n = b.read_int()?;
                if n == 0 {
                    break;
                }
                if !(0..=8192).contains(&n) {
                    return Err(invalid("invalid vehicle count"));
                }
                for _ in 0..n {
                    let [id, x, y, z, qx, qy, qz, qw, vx, vy, vz, speed, is_collide, wheels] =
                        b.read_floats()?;
                    let mut v = VehiclePhysics {
                        id: id as i32,
                        origin: [x, y, z],
                        rotation: [qx, qy, qz, qw],
                        velocity: [vx, vy, vz],
                        speed,
                        is_collide,
                        wheels: Vec::with_capacity(4),
                    };
                    for _ in 0..wheels as i32 {
                        v.wheels.push(b.read_floats()?);
                    }
                    vehicles.push(v);
                }
            }
            let n = b.read_int()?;
            let mut impulses = Vec::new();
            for _ in 0..n {
                impulses.push(ConstraintImpulse {
                    id: b.read_int()?,
                    vehicle_a: b.read_int()?,
                    vehicle_b: b.read_int()?,
                    impulse: f32::from_bits(b.read_int()? as u32),
                });
            }
            Ok((vehicles, impulses))
        })
    }
}

impl Drop for BulletBridge {
    fn drop(&mut self) {
        if !self.failed {
            let _ = self.request(SHUTDOWN_TIMEOUT, |b| {
                b.input.write_all(&[0])?;
                b.input.flush()?;
                let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
                while lock(&b.child).try_wait()?.is_none() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(())
            });
        }
        kill_and_reap(&mut lock(&self.child));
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
            include_str!("../../../../tools/bullet_bridge/BulletBridgeMain.java"),
            include_str!("../../../../tools/bullet_bridge/zombie/core/physics/Bullet.java"),
            include_str!("../../../../tools/bullet_bridge/zombie/debug/DebugLog.java"),
            include_str!(
                "../../../../tools/bullet_bridge/zombie/core/skinnedmodel/model/SkeletonBone.java"
            ),
        ] {
            hash.update(source.replace('\r', ""));
        }
        assert_eq!(
            format!("{:x}", hash.finalize()),
            include_str!("../../../../tools/bullet_bridge/classes/sources.sha256").trim(),
            "run sh tools/bullet_bridge/build.sh"
        );
    }

    /// The installed library: a world without a vehicle steps and answers.
    #[test]
    fn original_library_steps() -> io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        if !root.join("projectzomboid.jar").is_file() {
            return Ok(());
        }
        let mut b = BulletBridge::start(&root)?;
        b.init_world([32, 45, 33, 46], [32 * 256, 45 * 256])?;
        b.activate_chunk_map(0, 1024, 1440, 13)?;
        b.step()?;
        assert_eq!(b.read()?, (vec![], vec![]));
        Ok(())
    }

    /// The installed library: a ragdoll over a floor falls onto it, and one that was removed is gone.
    #[test]
    fn original_library_drops_a_ragdoll() -> io::Result<()> {
        use crate::zombie::core::physics::ragdoll_builder::RagdollPhysics;
        use crate::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
        use crate::zombie::zomboid_file_system::ZomboidFileSystem;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        if !root.join("projectzomboid.jar").is_file() {
            return Ok(());
        }
        let fs = ZomboidFileSystem::init_again(&root).map_err(io::Error::other)?;
        let (scripts, reactions) = RagdollPhysics::read_scripts(&fs)?;
        let clips =
            AnimationClips::shared_with_keyframes(&fs, "Human").map_err(io::Error::other)?;
        let mut b = BulletBridge::start(&root)?;
        scripts.to_bullet(&mut b, false)?;
        b.init_world([32, 45, 33, 46], [32 * 256, 45 * 256])?;
        b.activate_chunk_map(0, 1024, 1440, 13)?;
        let b = std::rc::Rc::new(std::cell::RefCell::new(b));
        let physics = RagdollPhysics::initialize(b.clone(), &scripts, reactions, &clips)?;
        assert!(physics.works());
        let mut b = b.borrow_mut();
        let at = [8240.5, 2.0, 11568.5];
        b.add_ragdoll(7, at, [0.0, 0.0, 0.0, 1.0])?;
        b.set_ragdoll_active(7, true)?;
        let before = b.simulate_ragdoll(7)?;
        for _ in 0..30 {
            b.step()?;
        }
        let after = b.simulate_ragdoll(7)?;
        assert_eq!(after.bones, RAGDOLL_BONES as i32);
        assert!(after
            .skeleton
            .iter()
            .chain(&after.bodies)
            .all(|v| v.is_finite()));
        assert_ne!(before.bodies, after.bodies, "30 steps move it");
        b.remove_ragdoll(7)?;
        b.step()?;
        assert_eq!(b.read()?, (vec![], vec![]));
        Ok(())
    }
}
