//! pz-dump soundemitter: FMODSoundEmitter, SoundManager, CharacterSoundEmitter and GameSounds with sound on, over a
//! recorder in place of FMOD. Pairs with SoundEmitterProbe.java (which documents the commands).
//! pz-dump fmodtable: the event and parameter tables the probe fills FMODManager with.
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::fmod::fmod::fmod_manager::FmodManager;
use zomboid_engine::fmod::fmod::fmod_sound_emitter::{AudioPlayer, FmodTables, SoundCore};
use zomboid_engine::fmod::javafmod::{Javafmod, Named};
use zomboid_engine::java::{self, float_to_string as f};
use zomboid_engine::zombie::audio::audio_system::AudioSystem;
use zomboid_engine::zombie::audio::sound_manager::{self, SoundManager, SoundOptions};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

fn fmodtable(root: &Path) -> Result<String, String> {
    let t = FmodTables::new(FmodManager::init(root)?);
    let mut sb = String::new();
    for p in &t.parameters {
        let _ = writeln!(sb, "P\t{}\t{}", p.name, p.flags);
    }
    for e in &t.events {
        let ps: Vec<String> = e.parameters.iter().map(|p| p.to_string()).collect();
        let _ = writeln!(
            sb,
            "E\t{}\t{}\t{}\t{}",
            e.path,
            e.has_sustain_points,
            e.length,
            ps.join(" ")
        );
    }
    Ok(sb)
}

/// What the stand-in native class of the probe keeps
#[derive(Default)]
pub(super) struct Recorder {
    log: Vec<String>,
    states: HashMap<i64, i32>,
    positions: HashMap<i64, i64>,
    next: i64,
}

impl Recorder {
    pub(super) fn starting_at(next: i64) -> Recorder {
        Recorder {
            next,
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub(super) struct Stub(pub(super) Rc<RefCell<Recorder>>);

impl Stub {
    pub(super) fn add(&self, s: String) {
        self.0.borrow_mut().log.push(s);
    }
    fn next(&self) -> i64 {
        let mut r = self.0.borrow_mut();
        r.next += 1;
        r.next
    }
    fn state(&self, i: i64) -> i32 {
        self.0.borrow().states.get(&i).copied().unwrap_or(2)
    }
    /// The last handle given out
    pub(super) fn last(&self) -> i64 {
        self.0.borrow().next
    }
    pub(super) fn set_state(&self, i: i64, s: i32) {
        self.0.borrow_mut().states.insert(i, s);
    }
}

fn list(v: &[f32]) -> String {
    v.iter().map(|&v| f(v)).collect::<Vec<_>>().join(" ")
}

impl Javafmod for Stub {
    fn studio_system_create_event_instance(&mut self, event: Named) -> i64 {
        let i = self.next();
        self.add(format!("create {} -> {i}", event.name));
        i
    }
    fn studio_load_event_sample_data(&mut self, event: Named) {
        self.add(format!("samples {}", event.name));
    }
    fn studio_event_instance_set_property(&mut self, i: i64, p: i32, v: f32) {
        self.add(format!("property {i} {p} {}", f(v)));
    }
    fn studio_event_instance_set_parameter_by_id(&mut self, i: i64, p: Named, v: f32) {
        self.add(format!("param {i} {} {}", p.name, f(v)));
    }
    fn studio_event_instance_set_parameter_by_name(&mut self, i: i64, n: &str, v: f32) {
        self.add(format!("paramname {i} {n} {}", f(v)));
    }
    fn studio_event_instance_set_volume(&mut self, i: i64, v: f32) {
        self.add(format!("volume {i} {}", f(v)));
    }
    fn studio_event_instance_3d(&mut self, i: i64, x: f32, y: f32, z: f32) {
        self.add(format!("pos {i} {}", list(&[x, y, z])));
    }
    fn studio_start_event(&mut self, i: i64) {
        self.set_state(i, 0);
        self.add(format!("start {i}"));
    }
    fn studio_event_instance_stop(&mut self, i: i64, immediate: bool) {
        self.add(format!("stop {i} {immediate}"));
    }
    fn studio_release_event_instance(&mut self, i: i64) {
        self.add(format!("release {i}"));
    }
    fn studio_event_instance_key_off(&mut self, i: i64) {
        self.add(format!("keyoff {i}"));
    }
    fn studio_get_playback_state(&mut self, i: i64) -> i32 {
        self.state(i)
    }
    fn studio_get_timeline_position(&mut self, i: i64) -> i64 {
        self.0.borrow().positions.get(&i).copied().unwrap_or(0)
    }
    fn studio_event_instance_set_timeline_position(&mut self, i: i64, p: i32) {
        self.add(format!("timeline {i} {p}"));
    }
    fn studio_system_set_parameter_by_id(&mut self, p: Named, v: f32) {
        self.add(format!("global {} {}", p.name, f(v)));
    }
    fn studio_vca_set_volume(&mut self, path: &str, v: f32) {
        self.add(format!("vca {path} {}", f(v)));
    }
    fn studio_bus_set_paused(&mut self, bus: &str, paused: bool) {
        self.add(format!("bus {bus} paused {paused}"));
    }
    fn studio_set_num_listeners(&mut self, n: i32) {
        self.add(format!("listeners {n}"));
    }
    fn studio_listener_3d(&mut self, l: i32, p: [f32; 3], v: [f32; 3], fw: [f32; 3], up: [f32; 3]) {
        self.add(format!(
            "listener {l} {} {} {} {}",
            list(&p),
            list(&v),
            list(&fw),
            list(&up)
        ));
    }
    fn system_set_reverb_default(&mut self, i: i32, p: i32) {
        self.add(format!("reverb {i} {p}"));
    }
    fn master_channel_group_stop(&mut self) {
        self.add("master stop".into());
    }
    fn non_bank_group_set_paused(&mut self, paused: bool) {
        self.add(format!("nonbank paused {paused}"));
    }
    fn system_update(&mut self) {
        self.add("update".into());
    }
    fn system_create_sound(&mut self, file: &str, mode: i64) -> i64 {
        let i = self.next();
        let file = file.replace('\\', "/");
        let file = file
            .rfind("/media/")
            .map_or(file.as_str(), |p| &file[p + 1..]);
        self.add(format!("sound {file} {mode} -> {i}"));
        i
    }
    fn system_play_sound(&mut self, s: i64, paused: bool) -> i64 {
        let i = self.next();
        self.set_state(i, 0);
        self.add(format!("play {s} {paused} -> {i}"));
        i
    }
    fn channel_set_volume(&mut self, c: i64, v: f32) {
        self.add(format!("cvolume {c} {}", f(v)));
    }
    fn channel_set_pitch(&mut self, c: i64, v: f32) {
        self.add(format!("cpitch {c} {}", f(v)));
    }
    fn channel_set_priority(&mut self, c: i64, p: i32) {
        self.add(format!("cpriority {c} {p}"));
    }
    fn channel_set_non_bank_group(&mut self, c: i64) {
        self.add(format!("cgroup {c}"));
    }
    fn channel_set_mode(&mut self, c: i64, m: i64) {
        self.add(format!("cmode {c} {m}"));
    }
    fn channel_set_3d_attributes(&mut self, c: i64, p: [f32; 3], v: [f32; 3]) {
        self.add(format!("cpos {c} {} {}", list(&p), list(&v)));
    }
    fn channel_set_3d_level(&mut self, c: i64, v: f32) {
        self.add(format!("clevel {c} {}", f(v)));
    }
    fn channel_set_3d_min_max_distance(&mut self, c: i64, min: f32, max: f32) {
        self.add(format!("cdistance {c} {} {}", f(min), f(max)));
    }
    fn channel_set_paused(&mut self, c: i64, p: bool) {
        self.add(format!("cpaused {c} {p}"));
    }
    fn channel_is_playing(&mut self, c: i64) -> bool {
        self.state(c) != 2
    }
    fn channel_stop(&mut self, c: i64) {
        self.set_state(c, 2);
        self.add(format!("cstop {c}"));
    }
}

pub(super) struct Out {
    pub(super) sb: String,
    n: i32,
    pub(super) stub: Stub,
    lcg: i64,
}

impl Out {
    pub(super) fn new(stub: Stub) -> Out {
        Out {
            sb: String::new(),
            n: 0,
            stub,
            lcg: 42,
        }
    }

    pub(super) fn line(&mut self, cmd: &str, result: &str) {
        let _ = writeln!(self.sb, "{} {cmd} = {result}", self.n);
        self.n += 1;
        for l in self.stub.0.borrow_mut().log.drain(..) {
            let _ = writeln!(self.sb, "  {l}");
        }
    }

    pub(super) fn rnd(&mut self, k: i32) -> i32 {
        self.lcg = self
            .lcg
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (((self.lcg as u64) >> 33) % k as u64) as i32
    }
}

fn seeded(seed: i64) -> Rc<dyn Fn(i32) -> i32> {
    let r = RefCell::new(RandAbstract::new(java::Random::new(seed)));
    Rc::new(move |max| r.borrow_mut().next(max))
}

fn interesting(core: &SoundCore, name: &str) -> bool {
    let g = &core.sounds.arena[core.sounds.sound_by_name[name]];
    let progress = core.tables.parameter("ActionProgressPercent");
    g.clips.len() > 1
        || g.max_instances_per_emitter > 0
        || g.clips.iter().any(|c| {
            c.event_description.is_some_and(|e| {
                let e = &core.tables.events[e];
                e.has_sustain_points || progress.is_some_and(|p| e.parameters.contains(&p))
            })
        })
}

fn random(a: &mut AudioSystem, o: &mut Out, commands: i32) {
    let mut names: Vec<String> = a
        .core
        .sounds
        .sounds
        .iter()
        .filter_map(|&i| a.core.sounds.arena[i].name.clone())
        .filter(|n| a.core.sounds.is_known_sound(Some(n)))
        .collect();
    names.sort_by(|x, y| java::string_compare_to(x, y));
    names.retain(|n| {
        let g = &a.core.sounds.arena[a.core.sounds.sound_by_name[n]];
        g.clips.iter().all(|c| c.file.is_none())
    });
    let some: Vec<String> = names
        .iter()
        .filter(|n| interesting(&a.core, n))
        .cloned()
        .collect();
    let _ = writeln!(o.sb, "SOUNDS {} {}", names.len(), some.len());
    let param_names = [
        "ShoeType",
        "CharacterMovementSpeed",
        "FootstepMaterial",
        "Inside",
        "RainIntensity",
        "ActionProgressPercent",
    ];
    let owner = a.core.new_parameter_list();
    let params = param_names.map(|n| a.core.new_local_parameter(n));
    for &p in &params[..4] {
        a.core.list_add(owner, p);
    }
    let em = [a.new_emitter(), a.new_emitter(), a.new_emitter()];
    a.emitter(em[0]).0.parameter_updater = Some(owner);
    a.emitter(em[1]).0.parameter_updater = Some(owner);
    a.emitter(em[1]).0.add_parameter(params[4]);
    a.emitter(em[1]).0.add_parameter(params[1]);
    let mut refs = [0i64; 8];
    let mut now = 1000;
    a.core.current_time_ms = now;
    for _ in 0..commands {
        let ei = o.rnd(3) as usize;
        let op = o.rnd(40);
        let r = refs[o.rnd(8) as usize];
        let name = if o.rnd(3) == 0 {
            names[o.rnd(names.len() as i32) as usize].clone()
        } else {
            some[o.rnd(some.len().min(10) as i32) as usize].clone()
        };
        let name = name.as_str();
        let mut cmd = format!("{ei} ");
        let mut res = String::new();
        let stub = o.stub.clone();
        let (e, core) = a.emitter(em[ei]);
        let mut played = None;
        match op {
            0..=7 => {
                cmd += &format!("play {name}");
                played = Some(e.play_sound(core, name));
            }
            8 => {
                cmd += &format!("playat {name}");
                let (x, y, z) = (10 + o.rnd(5), 20 + o.rnd(5), o.rnd(3));
                played = Some(e.play_sound_at(core, name, x, y, z));
            }
            9 => {
                cmd += &format!("playsquare {name}");
                let at = (30 + o.rnd(5), 40 + o.rnd(5), o.rnd(3));
                played = Some(e.play_sound_square(core, name, at));
            }
            10 => {
                cmd += &format!("playimplsquare {name}");
                let at = (30 + o.rnd(5), 40 + o.rnd(5), o.rnd(3));
                played = Some(e.play_sound_impl_square(core, name, at));
            }
            11 => {
                cmd += &format!("stop {r}");
                e.stop_sound(core, r);
            }
            12 => {
                cmd += &format!("stopdelay {r}");
                e.stop_sound_delay_release(core, r);
            }
            13 => {
                cmd += &format!("stoplocal {r}");
                e.stop_sound_local(core, r);
            }
            14 | 15 => {
                cmd += &format!("stoptrigger {r}");
                e.stop_or_trigger_sound(core, r);
            }
            16 => {
                cmd += &format!("stoptriggerlocal {r}");
                e.stop_or_trigger_sound_local(core, r);
            }
            17 => {
                cmd += &format!("stopname {name}");
                e.stop_sound_by_name(core, name);
            }
            18 => {
                cmd += &format!("stoptriggername {name}");
                e.stop_or_trigger_sound_by_name(core, name);
            }
            19 => {
                let v = o.rnd(11) as f32 / 10.0;
                cmd += &format!("setvolume {r} {}", f(v));
                e.set_volume(r, v);
            }
            20 => {
                cmd += "setvolumeall";
                e.set_volume_all(o.rnd(11) as f32 / 10.0);
            }
            21 => {
                cmd += &format!("cue {r}");
                e.trigger_cue(core, r);
            }
            22 => {
                if o.rnd(4) == 0 {
                    cmd += "stopall";
                    e.stop_all(core);
                } else {
                    cmd += "nothing";
                }
            }
            23 | 24 => {
                let p = param_names[o.rnd(6) as usize];
                let v = o.rnd(9) as f32;
                cmd += &format!("param {r} {p} {}", f(v));
                e.set_parameter_value_by_name(core, r, p, v);
            }
            25 => {
                cmd += &format!("timeline {r}");
                e.set_timeline_position(core, r, "Marker");
            }
            26 => {
                cmd += &format!("restart {r}");
                res = e.restart(core, r).to_string();
            }
            27 => {
                cmd += &format!("query {r} {name}");
                res = format!(
                    "{} {} {} {} {} {}",
                    e.is_playing(r),
                    e.is_playing_name(name),
                    e.has_sustain_points(core, r),
                    e.is_using_parameter(core, r, param_names[o.rnd(6) as usize]),
                    e.is_empty(),
                    e.has_sounds_to_start()
                );
            }
            28 => {
                let (x, y, z) = (
                    o.rnd(20) as f32 / 4.0,
                    o.rnd(20) as f32 / 4.0,
                    o.rnd(4) as f32 / 2.0,
                );
                e.set_pos(x, y, z);
                cmd += "positions";
                e.update_positions_only(core);
            }
            29 => {
                now += 100 + i64::from(o.rnd(900));
                core.current_time_ms = now;
                cmd += &format!("time {now}");
            }
            30..=32 => {
                let s = o.rnd(5);
                cmd += &format!("state {r} {s}");
                stub.set_state(r, s);
                let p = i64::from(o.rnd(20)) * 1000;
                stub.0.borrow_mut().positions.insert(r, p);
            }
            33 => {
                let p = o.rnd(6) as usize;
                core.parameters[params[p]].next = o.rnd(5) as f32;
                cmd += &format!("next {p}");
                if p < 4 {
                    core.list_update(owner);
                }
            }
            34 => {
                cmd += "clear";
                if e.is_empty() {
                    e.clear_parameters();
                    if ei == 1 {
                        e.add_parameter(params[4]);
                        e.add_parameter(params[1]);
                    }
                }
            }
            _ => {
                cmd += "tick";
                e.tick(core);
            }
        }
        if let Some(i) = played {
            refs[o.rnd(8) as usize] = i;
            res = i.to_string();
        }
        o.line(&cmd, &res);
    }
}

fn manager(a: &mut AudioSystem, o: &mut Out) {
    let mut music = SoundManager::default();
    // the options of a server: Core's defaults
    let options =
        SoundOptions::from_core(&zomboid_engine::zombie::core::core_options::CoreOptions::new());
    let mut now = 1_000_000;
    let mut update = |a: &mut AudioSystem, music: &SoundManager| {
        now += 40;
        let g = sound_manager::music_globals(music, &options, a.allow_music);
        a.update(now, &g, |_| {});
    };
    a.set_sound_volume(0.7);
    a.set_music_volume(0.3);
    a.set_ambient_volume();
    a.set_vehicle_engine_volume(0.5);
    let v = format!(
        "{} {} {} {}",
        f(a.sound_volume),
        f(a.music_volume),
        f(a.ambient_volume),
        f(a.vehicle_engine_volume)
    );
    o.line("volumes", &v);
    update(a, &music);
    o.line("update", "");
    music.set_music_state("InGame");
    update(a, &music);
    o.line("update ingame", "");
    for s in [
        "UIActivateButton",
        "UIToggleTickBox",
        "UISelectListItem",
        "NoSuchSound",
        "UIActivateButton",
    ] {
        let i = a.play_ui_sound(s);
        let r = format!(
            "{i} {} {}",
            a.is_playing_ui_sound_name(s),
            a.is_playing_ui_sound(i)
        );
        o.line(&format!("ui {s}"), &r);
        if s == "UIToggleTickBox" {
            a.stop_ui_sound(i);
            o.line("stopui", "");
        }
    }
    a.ui_sound_muted = true;
    let r = a.play_ui_sound("UIActivateButton");
    o.line("ui muted", &r.to_string());
    a.ui_sound_muted = false;
    for i in 101..140 {
        if o.stub.0.borrow().states.contains_key(&i) {
            o.stub.set_state(i, 2);
        }
    }
    update(a, &music);
    o.line("update after the ends", "");
    a.pause_sound_and_music();
    o.line("pause", &a.sound_is_paused.to_string());
    a.resume_sound_and_music();
    o.line("resume", &a.sound_is_paused.to_string());
    let text = |s: Option<String>| s.unwrap_or("null".into());
    let (vol, lib) = (options.music_volume, options.music_library);
    a.do_music("PlayerDied", vol, lib);
    let r = format!(
        "{} {} {}",
        a.is_playing_music(),
        text(a.get_current_music_name()),
        a.get_current_music_library().unwrap_or("null")
    );
    o.line("music", &r);
    a.do_music("PlayerDied", vol, lib);
    let r = a.is_playing_music().to_string();
    o.line("music again", &r);
    a.stop_music_named(Some("other"));
    let r = a.is_playing_music().to_string();
    o.line("stopmusic other", &r);
    a.stop_music_named(Some("playerdied"));
    let r = format!(
        "{} {}",
        a.is_playing_music(),
        text(a.get_current_music_name())
    );
    o.line("stopmusic", &r);
    a.play_night_ambient("MetaOwl");
    o.line("night", &a.ambient_piece_count().to_string());
    a.play_night_ambient("MetaOwl");
    o.line("night again", &a.ambient_piece_count().to_string());
    update(a, &music);
    o.line("update night", &a.ambient_piece_count().to_string());
    a.allow_music = false;
    update(a, &music);
    o.line("update no music", "");
    a.allow_music = true;
    a.core.players[0] = Some(AudioPlayer {
        x: 4000.25,
        y: 4001.5,
        z: 1.0,
        has_square: false,
        deaf: false,
        dead: false,
    });
    update(a, &music);
    o.line("update player", "");
    let r = a.play_ui_sound("UIActivateButton");
    o.line("ui player", &r.to_string());
    a.fix_3d_listener_position(true);
    o.line("listener menu", "");
    a.fix_3d_listener_position(false);
    o.line("listener world", "");
    a.listener_tick(0);
    o.line("listener tick", "");
    let r = format!(
        "{} {}",
        a.is_listener_in_range(4003.25, 4005.5, 5.0),
        a.is_listener_in_range(4003.25, 4005.5, 5.01)
    );
    o.line("inrange", &r);
    let sq = (4003, 4004, 1);
    let id = a.play_world_sound("WoodDoorOpen", sq);
    o.line("world sound", &(!a.emitter_ref(id).is_empty()).to_string());
    let (e, core) = a.emitter(id);
    e.set_volume_all(0.5);
    e.tick(core);
    o.line("world tick", &(!e.is_empty()).to_string());
    e.stop_all(core);
    o.line("world stop", &(!e.is_empty()).to_string());
    let r = a.play_sound("NoSuchSound2").is_none();
    o.line("play sound", &r.to_string());
    a.play_world_sound_choice("Thunder", sq, 3);
    o.line("world wav choice", "");
    for _ in 0..3 {
        a.play_impact_sound(sq, true, Some("Metal"), now);
        o.line("impact", "");
    }
    a.preview_sound("WoodDoorOpen");
    let r = a.is_preview_playing().to_string();
    o.line("preview", &r);
    a.preview_sound("PlayerDied");
    let r = a.is_preview_playing().to_string();
    o.line("preview music", &r);
    a.stop_preview();
    let r = a.is_preview_playing().to_string();
    o.line("preview stop", &r);
    let id = a.new_emitter();
    let (e, core) = a.emitter(id);
    let c = e.play_sound(core, "TutorialZombie");
    o.line("file", &e.is_playing(c).to_string());
    e.tick(core);
    o.line("file tick", &e.is_playing(c).to_string());
    e.set_3d(core, c, true);
    e.set_pitch(c, 0.5);
    e.tick(core);
    o.line("file 3d", &e.is_playing(c).to_string());
    o.stub.set_state(c, 2);
    e.tick(core);
    o.line("file end", &e.is_playing(c).to_string());
}

fn character(a: &mut AudioSystem, o: &mut Out) {
    let parameters = a.core.new_parameter_list();
    let mut ce = a.new_character_emitter(parameters);
    ce.set_pos(a, 1.5, 2.5, 1.0);
    for k in 0..6 {
        ce.play_footsteps(a, "HumanFootstepsCombined");
        let (f1, f2) = ce.footstep_handles();
        o.line("footstep", &format!("{f1} {f2}"));
        if k == 3 {
            o.stub.set_state(f1, 2);
        }
        ce.tick(a);
        o.line("tick", &ce.is_clear(a).to_string());
    }
    let voice = "VoiceMalePainFromLacerate";
    let v = ce.play_vocals(a, voice);
    let r = format!(
        "{} {} {}",
        ce.is_playing(a, v),
        ce.is_playing_name(a, voice),
        ce.has_sounds_to_start(a)
    );
    o.line("vocals", &r);
    let x = ce.play_sound(a, "EatingFruit");
    o.line("extra", &ce.is_playing(a, x).to_string());
    let positions = |a: &mut AudioSystem, px: f32| {
        ce.set_pos(a, px, 2.5, 1.0);
        for id in [ce.vocals, ce.footsteps, ce.extra] {
            let (e, core) = a.emitter(id);
            e.update_positions_only(core);
        }
    };
    positions(a, 3.0);
    o.line("positions", "");
    ce.tick(a);
    o.line("tick", "");
    positions(a, 4.0);
    o.line("positions", "");
    ce.each(a, |e, _| e.set_volume(x, 0.25));
    ce.tick(a);
    o.line("volume", "");
    ce.each(a, |e, core| e.stop_or_trigger_sound(core, x));
    o.line("stoptrigger", &ce.is_playing(a, x).to_string());
    ce.each(a, |e, core| e.stop_sound(core, v));
    o.line("stopsound", &ce.is_playing(a, v).to_string());
    ce.each(a, |e, core| e.stop_all(core));
    o.line("stopall", &ce.is_clear(a).to_string());
}

fn soundemitter(root: &Path, commands: i32) -> Result<String, String> {
    let sm = ScriptManager::load(root)?;
    let stub = Stub(Rc::new(RefCell::new(Recorder::starting_at(100))));
    let tables = FmodTables::new(FmodManager::init(root)?);
    let mut o = Out::new(stub.clone());
    let mut a = AudioSystem::new(Box::new(stub), tables);
    a.core.load_scripts(&sm.game_sounds, &sm.sound_timelines);
    let fs = ZomboidFileSystem::init(root)?;
    a.core.absolute_path = Rc::new(move |p| fs.get_absolute_path(p).map(str::to_string));
    a.core.rand = seeded(7);
    random(&mut a, &mut o, commands);
    o.sb.push_str("MANAGER\n");
    a.core.rand = seeded(8);
    a.restart_sound_manager();
    manager(&mut a, &mut o);
    a.stop();
    o.stub.0.borrow_mut().log.sort();
    o.line("stop", "");
    o.sb.push_str("CHARACTER\n");
    a.core.rand = seeded(9);
    character(&mut a, &mut o);
    Ok(o.sb)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a.get(1).map(String::as_str) {
        Some("fmodtable") if a.len() >= 3 => Some(fmodtable(Path::new(&a[2]))),
        Some("soundemitter") if a.len() >= 5 => Some(
            a[4].parse()
                .map_err(|e| format!("commands: {e}"))
                .and_then(|n| soundemitter(Path::new(&a[2]), n)),
        ),
        _ => None,
    }
}
