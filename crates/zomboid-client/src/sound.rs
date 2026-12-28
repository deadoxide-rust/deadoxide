//! Desktop sound the original way: the game's own FMOD Studio (`fmod.dll`, `fmodstudio.dll` in the player's install)
//! playing the game's banks (`media/sound/banks`), under the ported sound classes (`AudioHost`: SoundManager,
//! FMODSoundEmitter, CharacterSoundEmitter, IsoPlayer's sounds). Here are only the native calls (`Javafmod`), the
//! options and the calls of each frame.
//!
//! `--mute` runs FMOD with its no-sound output: every sound plays and ends in its time, nothing is heard. Without FMOD
//! there is no sound at all (the original's `-nosound` client). `--sound-log <file>` writes every started event with
//! its volume, position and parameters, every global parameter change and every VCA volume (the evidence when nothing
//! can be heard); `--sound-wav <file>` sets FMOD's WAV writer output (FMOD_OUTPUTTYPE_WAVWRITER), so FMOD's own mix
//! goes to that file instead of the speakers.
//!
//! FMOD is reached through `libfmod` (safe API, no `unsafe` here); the import libraries are made from a name list at
//! build time and both DLLs are delay-loaded (build.rs), so a machine without the game's FMOD still starts. Only with
//! the cargo feature `fmod` (Windows), on by default (`--no-default-features` builds without it).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use zomboid_engine::fmod::fmod::fmod_manager::FmodManager;
use zomboid_engine::fmod::fmod::fmod_sound_emitter::{AudioPlayer, FmodTables};
use zomboid_engine::fmod::javafmod::Javafmod;
use zomboid_engine::zombie::audio::footstep::{self, ListeningPlayer};
use zomboid_engine::zombie::audio::player_sounds::{PlayerSoundState, PlayerSounds};
use zomboid_engine::zombie::audio::sound_manager::{SoundManager, SoundOptions};
use zomboid_engine::zombie::core::core_options::CoreOptions;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::sound_host::AudioHost;

/// The options.ini of the profile, read into the Core option fields (not written back).
pub fn read_sound_options(cache_dir: &Path) -> SoundOptions {
    let mut core = CoreOptions::new();
    let mut log = Vec::new();
    if let Ok(text) = std::fs::read_to_string(cache_dir.join("options.ini")) {
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let field = match name {
                "soundVolume" => "optionSoundVolume",
                "musicVolume" => "optionMusicVolume",
                "ambientVolume" => "optionAmbientVolume",
                "vehicleEngineVolume" => "optionVehicleEngineVolume",
                "musicLibrary" => "optionMusicLibrary",
                "musicActionStyle" => "optionMusicActionStyle",
                _ => continue,
            };
            core.get_mut(field).parse(value.trim(), &mut log);
        }
    }
    for l in log {
        eprintln!("options.ini: {l}");
    }
    SoundOptions::from_core(&core)
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// What the client keeps of the sound system.
pub struct Sound {
    root: PathBuf,
    options: SoundOptions,
    /// FMOD, until the host takes it (None: not available)
    fmod: Option<Box<dyn Javafmod>>,
    host: Option<Rc<AudioHost>>,
    /// SoundManager of a world started without the menu session: the loading sets "InGame"
    world_music: SoundManager,
    /// the menu session drives the sound; a world started without it uses `world_frame`
    menu_driven: bool,
    camera_zoom: f32,
    /// `--sound-tail <seconds>`: the sounds a headless run started play on for this long before the exit (a diagnostic)
    tail: f32,
    #[cfg(all(feature = "fmod", windows))]
    release: Option<fmod_backend::Fmod>,
}

impl Sound {
    /// FMODManager.init from the command line (`--mute`, `--sound-log`, `--sound-wav`).
    fn from_args(root: &Path, cache_dir: &Path, args: &[String]) -> Sound {
        let mut world_music = SoundManager::default();
        let _ = world_music.set_music_state("InGame");
        #[allow(unused_mut)]
        let mut s = Sound {
            root: root.to_path_buf(),
            options: read_sound_options(cache_dir),
            fmod: None,
            host: None,
            world_music,
            menu_driven: false,
            camera_zoom: 0.0,
            tail: args
                .iter()
                .position(|a| a == "--sound-tail")
                .and_then(|i| args.get(i + 1)?.parse().ok())
                .unwrap_or(0.0),
            #[cfg(all(feature = "fmod", windows))]
            release: None,
        };
        #[cfg(all(feature = "fmod", windows))]
        {
            let mute = args.iter().any(|a| a == "--mute");
            let log = arg_value(args, "--sound-log").map(PathBuf::from);
            let wav = arg_value(args, "--sound-wav").map(PathBuf::from);
            match fmod_backend::Fmod::open(root, mute, log.as_deref(), wav.as_deref()) {
                Ok(f) => {
                    s.release = Some(f.clone());
                    s.fmod = Some(Box::new(f));
                }
                Err(e) => eprintln!("sound: FMOD not available ({e}); running silent"),
            }
        }
        #[cfg(not(all(feature = "fmod", windows)))]
        {
            let _ = (args, arg_value);
            eprintln!("sound: built without the `fmod` feature; running silent");
        }
        s
    }

    /// The host of a world without a menu session, made on its first frame.
    fn world_host(&mut self) -> Option<Rc<AudioHost>> {
        if let (None, Some(fmod)) = (&self.host, self.fmod.take()) {
            match load_world_host(&self.root, &self.options, fmod) {
                Ok(h) => self.host = Some(Rc::new(h)),
                Err(e) => eprintln!("sound: {e}"),
            }
        }
        self.host.clone()
    }
}

/// The sound scripts and the client's RNG for a world without a menu session.
fn load_world_host(
    root: &Path,
    options: &SoundOptions,
    fmod: Box<dyn Javafmod>,
) -> Result<AudioHost, String> {
    use zomboid_engine::java::Random;
    use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
    use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
    let scripts = ScriptManager::load(root)?;
    let tables = FmodTables::new(FmodManager::init(root)?);
    let rand = std::cell::RefCell::new(RandAbstract::new(Random::new(now_ms())));
    let root = root.to_path_buf();
    Ok(AudioHost::new(
        fmod,
        tables,
        &scripts,
        Rc::new(move |n| rand.borrow_mut().next(n)),
        Rc::new(move |f| {
            let p = zomboid_engine::zombie::modding::loaded_mods::path(&root, f);
            p.is_file().then(|| p.to_string_lossy().into_owned())
        }),
        options,
    ))
}

/// System.currentTimeMillis()
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

thread_local! {
    /// The client's sound system (FMOD Studio is driven from the main thread only), set once by `init`.
    static SOUND: std::cell::RefCell<Option<Sound>> = const { std::cell::RefCell::new(None) };
}

/// Starts the sound system for this run (no effect after the first call).
pub fn init(root: &Path, cache_dir: &Path, args: &[String]) {
    SOUND.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            *s = Some(Sound::from_args(root, cache_dir, args));
        }
    });
}

/// Releases the sound system (FMOD Studio's `release`, which also finalizes the WAV writer's header) before the
/// process exits; a sound asked for later finds none.
pub fn shutdown() {
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f32() < with(|s| s.tail).unwrap_or(0.0) {
        world_frame();
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    let s = SOUND.with(|s| s.borrow_mut().take());
    #[cfg(all(feature = "fmod", windows))]
    if let Some(f) = s.as_ref().and_then(|s| s.release.as_ref()) {
        f.release();
    }
    drop(s);
}

fn with<R>(f: impl FnOnce(&mut Sound) -> R) -> Option<R> {
    SOUND.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Gives a menu session the sound: a new one the first time, then the same one, whose music goes on.
pub fn attach(session: &mut MenuSession) {
    with(|s| {
        s.menu_driven = true;
        let r = match (&s.host, s.fmod.take()) {
            (Some(h), _) => session.adopt_audio(h.clone()),
            (None, Some(fmod)) => FmodManager::init(&s.root)
                .and_then(|m| session.attach_audio(fmod, FmodTables::new(m)))
                .map(|h| s.host = Some(h)),
            (None, None) => Ok(()),
        };
        if let Err(e) = r {
            eprintln!("sound: {e}");
        }
    });
}

/// The sound of this run, if there is any.
pub fn host() -> Option<Rc<AudioHost>> {
    with(|s| {
        if s.menu_driven {
            s.host.clone()
        } else {
            s.world_host()
        }
    })
    .flatten()
}

/// The frame of a world without a menu session: IsoWorld.update's emitters and SoundManager.Update.
pub fn world_frame() {
    let Some(h) = host() else { return };
    with(|s| {
        if !s.menu_driven {
            let now = now_ms();
            h.system.borrow_mut().update_world_emitters(now);
            h.update(now, &s.world_music, &s.options);
        }
    });
}

/// IsoPlayer.update's sounds of the local player.
pub fn player_update(state: &PlayerSoundState, has_square: bool) {
    let Some(h) = host() else { return };
    let mut a = h.system.borrow_mut();
    a.core.num_players = 1;
    a.core.players[0] = Some(AudioPlayer {
        x: state.x,
        y: state.y,
        z: state.z,
        has_square,
        deaf: state.deaf,
        dead: state.dead,
    });
    h.player.borrow_mut().update(&mut a, state);
}

/// IsoPlayer.DoFootstepSound(kind): the sound
pub fn player_footstep(kind: &str) {
    if let Some(h) = host() {
        h.player
            .borrow_mut()
            .do_footstep_sound(&mut h.system.borrow_mut(), kind);
    }
}

/// ParameterCameraZoom's value, set by the view each frame
pub fn set_camera_zoom(zoom: f32, min: f32, max: f32) {
    with(|s| s.camera_zoom = (zoom - min) / (max - min));
}

pub fn camera_zoom() -> f32 {
    with(|s| s.camera_zoom).unwrap_or(0.0)
}

/// `character.playSound(file)` of the local player
pub fn play_player(file: &str) -> i64 {
    host().map_or(0, |h| h.play_player(file))
}

/// `square.playSound(file)`
pub fn play_square(file: &str, square: (i32, i32, i32)) -> i64 {
    host().map_or(0, |h| h.play_square(file, square))
}

/// Runs `f` on the zombies' sounds.
pub fn with_zombies<R>(
    f: impl FnOnce(
        &mut zomboid_engine::zombie::audio::zombie_sounds::ZombieSounds,
        &mut zomboid_engine::zombie::audio::audio_system::AudioSystem,
    ) -> R,
) -> Option<R> {
    let h = host()?;
    let r = f(&mut h.zombies.borrow_mut(), &mut h.system.borrow_mut());
    Some(r)
}

/// Runs `f` on the local player's sounds.
pub fn with_player<R>(
    f: impl FnOnce(
        &mut PlayerSounds,
        &mut zomboid_engine::zombie::audio::audio_system::AudioSystem,
    ) -> R,
) -> Option<R> {
    let h = host()?;
    let r = f(&mut h.player.borrow_mut(), &mut h.system.borrow_mut());
    Some(r)
}

/// The player's footstep parameter values at the moment of the step.
#[derive(Clone, Copy, Debug)]
pub struct FootstepParams {
    pub material: footstep::FootstepMaterial,
    pub material2: footstep::FootstepMaterial2,
    pub shoe: footstep::ShoeType,
}

impl FootstepParams {
    /// ParameterFootstepMaterial / 2 of the player on square (x, y, z) of the scene, single player (one listener,
    /// the player alone in IsoPlayer.players). The puddles are the drawn ones (scene/puddles.rs).
    pub fn at(
        scene: &zomboid_scene::scene::Scene,
        x: i32,
        y: i32,
        z: i32,
        player_z: f32,
        shoe: footstep::ShoeType,
    ) -> FootstepParams {
        use zomboid_engine::zombie::iso::iso_grid_square::GetSquare as _;
        let Some(st) = scene.state.as_ref() else {
            return FootstepParams {
                material: footstep::FootstepMaterial::Concrete,
                material2: footstep::FootstepMaterial2::None,
                shoe,
            };
        };
        let sq = st.get_grid_square(x, y, z);
        let me = [Some(ListeningPlayer {
            is_character: true,
            z: player_z,
            deaf: false,
        })];
        let (material, err) = footstep::footstep_material(
            1,
            &me,
            player_z,
            sq,
            st.grid_square_is_snow((x, y, z)),
            &st.world.sprites,
            &st.world.alias,
        );
        if let Some(e) = err {
            log::error!("{e}");
        }
        let material2 =
            footstep::footstep_material2(sq, st.puddles_in_ground((x, y, z)), &st.world.sprites);
        FootstepParams {
            material,
            material2,
            shoe,
        }
    }
}

#[cfg(all(feature = "fmod", windows))]
mod fmod_backend {
    use libfmod::{
        Attributes3d, Channel, ChannelGroup, EventDescription, EventInstance, EventProperty,
        OutputType, PlaybackState, ReverbProperties, StopMode, Studio, System, Vector,
    };
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Write as _;
    use std::path::Path;
    use std::rc::Rc;
    use zomboid_engine::fmod::javafmod::*;
    use zomboid_engine::zombie::audio::sound_manager as smod;

    /// FMOD, until `release`.
    #[derive(Clone)]
    pub struct Fmod(Rc<RefCell<Option<Native>>>);

    /// An event instance, and what the log says of it.
    struct Instance {
        inst: EventInstance,
        name: String,
        volume: f32,
        pos: [f32; 3],
        params: Vec<(String, f32)>,
    }

    struct Native {
        studio: Studio,
        core: System,
        /// FMODManager.channelGroupInGameNonBankSounds
        non_bank: ChannelGroup,
        /// by the event's index in FmodTables (None: FMOD does not know the path)
        events: HashMap<usize, Option<EventDescription>>,
        instances: HashMap<i64, Instance>,
        sounds: HashMap<i64, (libfmod::Sound, String)>,
        channels: HashMap<i64, (Channel, String)>,
        next: i64,
        log: Option<std::fs::File>,
        start: std::time::Instant,
        /// the last STATUS line's time in the log (ms since start)
        last_status_ms: u128,
        /// the WAV writer's file name, alive while FMOD runs
        _wav: Option<std::ffi::CString>,
    }

    fn vector([x, y, z]: [f32; 3]) -> Vector {
        Vector { x, y, z }
    }

    /// FMOD_Studio_EventInstance3D: the native shim takes only a position; the orientation it gives is UNKNOWN, here
    /// SoundListener.tick's
    fn attributes(pos: [f32; 3]) -> Attributes3d {
        let f = std::f32::consts::FRAC_1_SQRT_2;
        Attributes3d {
            position: vector(pos),
            velocity: vector([0.0; 3]),
            forward: vector([-f, -f, 0.0]),
            up: vector([0.0, 0.0, 1.0]),
        }
    }

    fn err(e: libfmod::Error) -> String {
        format!("{e:?}")
    }

    impl Fmod {
        /// fmod.fmod.FMODManager.init: create, (the output), init, 3D settings, the banks, the channel group.
        pub fn open(
            root: &Path,
            mute: bool,
            log: Option<&Path>,
            wav: Option<&Path>,
        ) -> Result<Fmod, String> {
            for dll in ["fmod.dll", "fmodstudio.dll"] {
                if !root.join(dll).is_file() {
                    return Err(format!("no {dll} in {}", root.display()));
                }
            }
            // the delay-loaded DLLs are found through PATH: the game folder first
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut dirs = vec![root.to_path_buf()];
            dirs.extend(std::env::split_paths(&path));
            if let Ok(p) = std::env::join_paths(dirs) {
                std::env::set_var("PATH", p);
            }
            let studio = Studio::create().map_err(err)?;
            let core = studio.get_core_system().map_err(err)?;
            let mut wav_name = None;
            if let Some(w) = wav {
                core.set_output(OutputType::WavWriter).map_err(err)?;
                wav_name = Some(
                    std::ffi::CString::new(w.to_string_lossy().as_bytes())
                        .map_err(|e| e.to_string())?,
                );
            } else if mute {
                core.set_output(OutputType::NoSound).map_err(err)?;
            }
            let extra = wav_name
                .as_ref()
                .map(|c| c.as_ptr() as *mut std::ffi::c_void);
            studio
                .initialize(
                    smod::INIT_MAX_CHANNELS,
                    smod::INIT_STUDIO_FLAGS,
                    smod::INIT_FLAGS,
                    extra,
                )
                .map_err(err)?;
            core.set_3d_settings(1.0, 1.0, 1.0).map_err(err)?;
            for bank in smod::BANKS {
                let p = root.join("media/sound/banks").join(format!("{bank}.bank"));
                if !p.is_file() {
                    continue;
                }
                if let Err(e) = studio.load_bank_file(&p.to_string_lossy(), 0u32) {
                    eprintln!("sound: bank {bank}: {e:?}");
                }
            }
            // "InGameNonBank"; unnamed: libfmod passes a dangling pointer for a name
            let non_bank = core.create_channel_group(None).map_err(err)?;
            let log = log.and_then(|p| match std::fs::File::create(p) {
                Ok(f) => Some(f),
                Err(e) => {
                    eprintln!("sound log {}: {e}", p.display());
                    None
                }
            });
            let mut n = Native {
                studio,
                core,
                non_bank,
                events: HashMap::new(),
                instances: HashMap::new(),
                sounds: HashMap::new(),
                channels: HashMap::new(),
                next: 0,
                log,
                start: std::time::Instant::now(),
                last_status_ms: 0,
                _wav: wav_name,
            };
            n.line(|| format!("INIT mute={mute}"));
            Ok(Fmod(Rc::new(RefCell::new(Some(n)))))
        }

        /// FMOD_Studio_System_Release; every later call does nothing.
        pub fn release(&self) {
            if let Some(n) = self.0.borrow_mut().take() {
                let _ = n.studio.release();
            }
        }

        fn run<R: Default>(&self, f: impl FnOnce(&mut Native) -> R) -> R {
            self.0.borrow_mut().as_mut().map(f).unwrap_or_default()
        }

        fn instance(&self, inst: i64, f: impl FnOnce(&mut Instance)) {
            self.run(|n| {
                if let Some(i) = n.instances.get_mut(&inst) {
                    f(i);
                }
            });
        }

        fn channel(&self, channel: i64, f: impl FnOnce(&Channel)) {
            self.run(|n| {
                if let Some((c, _)) = n.channels.get(&channel) {
                    f(c);
                }
            });
        }
    }

    impl Native {
        fn line(&mut self, l: impl FnOnce() -> String) {
            if let Some(f) = &mut self.log {
                let _ = writeln!(f, "{} {}", self.start.elapsed().as_millis(), l());
            }
        }

        fn event(&mut self, event: Named) -> Option<EventDescription> {
            let studio = self.studio;
            *self
                .events
                .entry(event.index)
                .or_insert_with(|| studio.get_event(event.name).ok())
        }

        fn handle(&mut self) -> i64 {
            self.next += 1;
            self.next
        }

        /// What the mixer is doing: the output type, the drivers and the channels playing.
        fn status(&self) -> String {
            let core = &self.core;
            format!(
                "STATUS output={:?} drivers={:?} driver={:?} channels_playing={:?} instances={}",
                core.get_output(),
                core.get_num_drivers(),
                core.get_driver(),
                core.get_channels_playing(),
                self.instances.len()
            )
        }
    }

    impl Javafmod for Fmod {
        fn studio_system_create_event_instance(&mut self, event: Named) -> i64 {
            self.run(|n| {
                let Some(inst) = n.event(event).and_then(|d| d.create_instance().ok()) else {
                    return 0;
                };
                let id = n.handle();
                n.instances.insert(
                    id,
                    Instance {
                        inst,
                        name: event.name.to_string(),
                        volume: 1.0,
                        pos: [0.0; 3],
                        params: Vec::new(),
                    },
                );
                id
            })
        }
        fn studio_load_event_sample_data(&mut self, event: Named) {
            self.run(|n| {
                if let Some(d) = n.event(event) {
                    let _ = d.load_sample_data();
                }
            });
        }
        fn studio_event_instance_set_property(&mut self, inst: i64, property: i32, value: f32) {
            let p = match property {
                PROPERTY_MINIMUM_DISTANCE => EventProperty::MinimumDistance,
                PROPERTY_MAXIMUM_DISTANCE => EventProperty::MaximumDistance,
                _ => return,
            };
            self.instance(inst, |i| {
                let _ = i.inst.set_property(p, value);
            });
        }
        fn studio_event_instance_set_parameter_by_id(
            &mut self,
            inst: i64,
            parameter: Named,
            value: f32,
        ) {
            self.studio_event_instance_set_parameter_by_name(inst, parameter.name, value);
        }
        fn studio_event_instance_set_parameter_by_name(
            &mut self,
            inst: i64,
            name: &str,
            value: f32,
        ) {
            self.instance(inst, |i| {
                if i.inst.set_parameter_by_name(name, value, false).is_ok() {
                    match i.params.iter_mut().find(|p| p.0 == name) {
                        Some(p) => p.1 = value,
                        None => i.params.push((name.to_string(), value)),
                    }
                }
            });
        }
        fn studio_event_instance_set_volume(&mut self, inst: i64, volume: f32) {
            self.instance(inst, |i| {
                i.volume = volume;
                let _ = i.inst.set_volume(volume);
            });
        }
        fn studio_event_instance_3d(&mut self, inst: i64, x: f32, y: f32, z: f32) {
            self.instance(inst, |i| {
                i.pos = [x, y, z];
                let _ = i.inst.set_3d_attributes(attributes(i.pos));
            });
        }
        fn studio_start_event(&mut self, inst: i64) {
            self.run(|n| {
                let Some(i) = n.instances.get(&inst) else {
                    return;
                };
                let r = i.inst.start();
                let l = format!(
                    "START {inst} {} volume={} pos={:?} params={:?}{}",
                    i.name,
                    i.volume,
                    i.pos,
                    i.params,
                    r.err().map(|e| format!(" ERROR {e:?}")).unwrap_or_default()
                );
                n.line(|| l);
            });
        }
        fn studio_event_instance_stop(&mut self, inst: i64, immediate: bool) {
            self.run(|n| {
                if let Some(i) = n.instances.get(&inst) {
                    let _ = i.inst.stop(if immediate {
                        StopMode::Immediate
                    } else {
                        StopMode::AllowFadeout
                    });
                    let l = format!("STOP {inst} {}", i.name);
                    n.line(|| l);
                }
            });
        }
        fn studio_release_event_instance(&mut self, inst: i64) {
            self.run(|n| {
                if let Some(i) = n.instances.remove(&inst) {
                    let _ = i.inst.release();
                }
            });
        }
        fn studio_event_instance_key_off(&mut self, inst: i64) {
            self.instance(inst, |i| {
                let _ = i.inst.key_off();
            });
        }
        fn studio_get_playback_state(&mut self, inst: i64) -> i32 {
            self.0
                .borrow()
                .as_ref()
                .and_then(|n| n.instances.get(&inst)?.inst.get_playback_state().ok())
                .map_or(PLAYBACK_STOPPED, |s| match s {
                    PlaybackState::Playing => PLAYBACK_PLAYING,
                    PlaybackState::Sustaining => PLAYBACK_SUSTAINING,
                    PlaybackState::Stopped => PLAYBACK_STOPPED,
                    PlaybackState::Starting => PLAYBACK_STARTING,
                    PlaybackState::Stopping => PLAYBACK_STOPPING,
                })
        }
        fn studio_get_timeline_position(&mut self, inst: i64) -> i64 {
            self.run(|n| {
                let i = n.instances.get(&inst)?;
                i.inst.get_timeline_position().ok().map(i64::from)
            })
            .unwrap_or(0)
        }
        fn studio_event_instance_set_timeline_position(&mut self, inst: i64, position: i32) {
            self.instance(inst, |i| {
                let _ = i.inst.set_timeline_position(position);
            });
        }

        fn studio_system_set_parameter_by_id(&mut self, parameter: Named, value: f32) {
            self.run(|n| {
                n.line(|| format!("GLOBAL {} {value}", parameter.name));
                let _ = n.studio.set_parameter_by_name(parameter.name, value, false);
            });
        }
        fn studio_vca_set_volume(&mut self, path: &str, volume: f32) {
            self.run(|n| {
                let set = n.studio.get_vca(path).and_then(|v| v.set_volume(volume));
                n.line(|| match &set {
                    Ok(()) => format!("VCA {path} {volume}"),
                    Err(e) => format!("VCA {path} {volume} FAILED {e}"),
                });
            });
        }
        fn studio_bus_set_paused(&mut self, bus: &str, paused: bool) {
            self.run(|n| {
                n.line(|| format!("BUS {bus} paused={paused}"));
                if let Ok(b) = n.studio.get_bus(bus) {
                    let _ = b.set_paused(paused);
                }
            });
        }
        fn studio_set_num_listeners(&mut self, count: i32) {
            self.run(|n| {
                let _ = n.studio.set_num_listeners(count);
            });
        }
        fn studio_listener_3d(
            &mut self,
            listener: i32,
            position: [f32; 3],
            velocity: [f32; 3],
            forward: [f32; 3],
            up: [f32; 3],
        ) {
            self.run(|n| {
                let a = Attributes3d {
                    position: vector(position),
                    velocity: vector(velocity),
                    forward: vector(forward),
                    up: vector(up),
                };
                let _ = n.studio.set_listener_attributes(listener, a, None);
            });
        }
        fn system_set_reverb_default(&mut self, instance: i32, preset: i32) {
            self.run(|n| {
                // FMOD_PRESET_OFF, the only one the ported classes ask for
                if preset == 0 {
                    let _ = n
                        .core
                        .set_reverb_properties(instance, ReverbProperties::off());
                }
            });
        }
        fn master_channel_group_stop(&mut self) {
            self.run(|n| {
                if let Ok(g) = n.core.get_master_channel_group() {
                    let _ = g.stop();
                }
            });
        }
        fn non_bank_group_set_paused(&mut self, paused: bool) {
            self.run(|n| {
                let _ = n.non_bank.set_paused(paused);
            });
        }
        fn system_update(&mut self) {
            self.run(|n| {
                let _ = n.studio.update();
                let now = n.start.elapsed().as_millis();
                if n.log.is_some() && now >= n.last_status_ms + 2000 {
                    n.last_status_ms = now;
                    let l = n.status();
                    n.line(|| l);
                }
            });
        }

        fn system_create_sound(&mut self, file: &str, mode: i64) -> i64 {
            self.run(|n| match n.core.create_sound(file, mode as u32, None) {
                Ok(s) => {
                    let id = n.handle();
                    n.sounds.insert(id, (s, file.to_string()));
                    id
                }
                Err(e) => {
                    n.line(|| format!("NO SOUND {file}: {e:?}"));
                    0
                }
            })
        }
        fn system_play_sound(&mut self, sound: i64, paused: bool) -> i64 {
            self.run(|n| {
                let Some((s, file)) = n.sounds.get(&sound).cloned() else {
                    return 0;
                };
                let Ok(c) = n.core.play_sound(s, None, paused) else {
                    return 0;
                };
                let id = n.handle();
                n.line(|| format!("PLAY {id} {file}"));
                n.channels.insert(id, (c, file));
                id
            })
        }
        fn channel_set_volume(&mut self, channel: i64, volume: f32) {
            self.channel(channel, |c| {
                let _ = c.set_volume(volume);
            });
        }
        fn channel_set_pitch(&mut self, channel: i64, pitch: f32) {
            self.channel(channel, |c| {
                let _ = c.set_pitch(pitch);
            });
        }
        fn channel_set_priority(&mut self, channel: i64, priority: i32) {
            self.channel(channel, |c| {
                let _ = c.set_priority(priority);
            });
        }
        fn channel_set_non_bank_group(&mut self, channel: i64) {
            self.run(|n| {
                if let Some((c, _)) = n.channels.get(&channel) {
                    let _ = c.set_channel_group(n.non_bank);
                }
            });
        }
        fn channel_set_mode(&mut self, channel: i64, mode: i64) {
            self.channel(channel, |c| {
                let _ = c.set_mode(mode as u32);
            });
        }
        fn channel_set_3d_attributes(
            &mut self,
            channel: i64,
            position: [f32; 3],
            velocity: [f32; 3],
        ) {
            self.channel(channel, |c| {
                let _ = c.set_3d_attributes(Some(vector(position)), Some(vector(velocity)));
            });
        }
        fn channel_set_3d_level(&mut self, channel: i64, level: f32) {
            self.channel(channel, |c| {
                let _ = c.set_3d_level(level);
            });
        }
        fn channel_set_3d_min_max_distance(&mut self, channel: i64, min: f32, max: f32) {
            self.channel(channel, |c| {
                let _ = c.set_3d_min_max_distance(min, max);
            });
        }
        fn channel_set_paused(&mut self, channel: i64, paused: bool) {
            self.channel(channel, |c| {
                let _ = c.set_paused(paused);
            });
        }
        fn channel_is_playing(&mut self, channel: i64) -> bool {
            self.run(|n| {
                let playing = n
                    .channels
                    .get(&channel)
                    .is_some_and(|(c, _)| c.is_playing().unwrap_or(false));
                if !playing {
                    n.channels.remove(&channel);
                }
                playing
            })
        }
        fn channel_stop(&mut self, channel: i64) {
            self.run(|n| {
                if let Some((c, _)) = n.channels.remove(&channel) {
                    let _ = c.stop();
                }
            });
        }
    }
}
