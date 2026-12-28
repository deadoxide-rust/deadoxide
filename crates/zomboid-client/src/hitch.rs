//! The port's own stutter detector (not the original's), always on. It writes, in `<cachedir>/Logs/`:
//! - `hitches.txt`: a line for each frame far longer than the ones before it (HITCH), each second under `SLOW_FPS`
//!   (SLOW) and each freeze, while it lasts (FREEZE), with the place and what the time went to; then a summary;
//! - `fps-world.csv` and `fps-menu.csv`: a row for each second of the last run.
//!
//! F8 shows the panel. A new piece of code is measured with one `zomboid_engine::perf::span`, nothing changes here.
//! Times of the window's thread are `parts` (they add up to the frame) and `detail` (spans, inside the parts and inside
//! each other); the other threads' and the graphics card's are told apart. A card time is of a few frames before.
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use zomboid_engine::perf::{self, Timing};
use zomboid_ui::{HudDrawList, UiRenderer};

use crate::frame_profile::Frame;

/// The frames the normal time is taken from, and the bars of the panel
const RECENT: usize = 240;
/// The frames that only teach what is normal: the first ones of the world are the loading's end
const LEARN: usize = RECENT / 4;
/// A shorter frame is never a hitch
const HITCH_MS: f64 = 30.0;
/// How many times the normal frame a hitch is
const HITCH_TIMES: f64 = 2.5;
const SLOW_FPS: f64 = 40.0;
/// A frame that has not ended after these seconds is a freeze, told at each of them
const FREEZE_S: [f64; 4] = [1.0, 5.0, 20.0, 60.0];
/// `hitches.txt` starts again over this size
const MAX_BYTES: u64 = 4 << 20;
const PARTS: usize = 13;
/// `gpu_profile` names its times so
pub const GPU: &str = "GPU ";

/// What the world was doing in a frame.
#[derive(Clone, Copy, Default)]
pub struct Scene {
    pub zombies: usize,
    pub km_hour: Option<f32>,
    /// chunk pictures painted since the renderer started
    pub chunk_paints: u64,
}

type Parts = [(&'static str, f64); PARTS];

/// The frame's time by part, in a fixed order. `total`: from the end of the frame before; `waited`: the frame limit's
/// sleep.
fn parts(f: &Frame, total: f64, waited: f64) -> Parts {
    let simulated = f.population + f.player_combat_ms + f.world_lua_ms;
    let named = f.sim + f.stream + f.color + f.depth + f.acquire + f.draw + f.ui + f.present;
    let mut p = [
        ("session+Lua", f.session),
        ("population", f.population),
        ("player+zombies", f.player_combat_ms),
        ("world objects", f.world_lua_ms),
        ("simulation other", f.sim - simulated),
        ("map streaming", f.stream),
        ("textures to GPU", f.color),
        ("map to GPU", f.depth),
        ("wait for GPU", f.acquire + f.present),
        ("draw", f.draw),
        ("interface", f.ui),
        ("frame other", f.cpu - named),
        ("outside the frame", total - f.cpu - f.session - waited),
    ];
    for (_, ms) in &mut p {
        *ms = ms.max(0.0);
    }
    p
}

fn list<'a>(parts: impl IntoIterator<Item = (&'a str, f64)>, least: f64) -> String {
    let mut p: Vec<_> = parts.into_iter().filter(|(_, ms)| *ms >= least).collect();
    p.sort_by(|a, b| b.1.total_cmp(&a.1));
    let shown: Vec<_> = p.iter().map(|(n, ms)| format!("{n} {ms:.1}")).collect();
    shown.join(", ")
}

/// The twelve longest timings that `keep` takes.
fn spans(times: &[Timing], least: f64, keep: impl Fn(&Timing) -> bool) -> String {
    let shown = times.iter().filter(|t| t.ms >= least && keep(t)).take(12);
    let shown: Vec<_> = shown
        .map(|t| match t.count {
            1 => format!("{} {:.1}", t.name, t.ms),
            n => format!("{} {:.1} ({n}x, longest {:.1})", t.name, t.ms, t.longest),
        })
        .collect();
    shown.join(", ")
}

fn is_gpu(t: &Timing) -> bool {
    t.name.starts_with(GPU)
}

fn running() -> String {
    let shown = perf::running().into_iter().map(|(name, worker, ms)| {
        let thread = if worker { "worker" } else { "window" };
        format!("{name} [{thread}] for {ms:.0} ms")
    });
    shown.collect::<Vec<_>>().join(", ")
}

/// One second of frames.
#[derive(Default)]
struct Second {
    ms: f64,
    frames: u32,
    worst: f64,
    hitches: u32,
    parts: Parts,
    times: Vec<Timing>,
    paints: u64,
    map_changes: u64,
}

impl Second {
    fn add(&mut self, total: f64, parts: &Parts, times: &[Timing]) {
        self.ms += total;
        self.frames += 1;
        self.worst = self.worst.max(total);
        for (sum, (name, ms)) in self.parts.iter_mut().zip(parts) {
            *sum = (name, sum.1 + ms);
        }
        for t in times {
            let mut known = self.times.iter_mut();
            match known.find(|k| k.name == t.name && k.worker == t.worker) {
                Some(k) => {
                    k.ms += t.ms;
                    k.count += t.count;
                    k.longest = k.longest.max(t.longest);
                }
                None => self.times.push(t.clone()),
            }
        }
    }
}

/// The run so far, for the summary.
#[derive(Default)]
struct Run {
    frames: u64,
    ms: f64,
    /// frames by half millisecond, the last for all the longer ones
    by_time: Vec<u64>,
    /// hitches by their longest part: how many, and their milliseconds
    causes: BTreeMap<&'static str, (u32, f64)>,
    worst: Vec<(f64, String)>,
}

impl Run {
    fn frame(&mut self, ms: f64) {
        self.frames += 1;
        self.ms += ms;
        self.by_time.resize(2000, 0);
        self.by_time[((ms * 2.0) as usize).min(1999)] += 1;
    }

    /// The time that the given share of the frames stays under.
    fn under(&self, share: f64) -> f64 {
        let mut left = (self.frames as f64 * share) as u64;
        for (i, n) in self.by_time.iter().enumerate() {
            if *n > left {
                return (i + 1) as f64 / 2.0;
            }
            left -= n;
        }
        0.0
    }

    fn summary(&self) -> Option<String> {
        if self.frames == 0 {
            return None;
        }
        let mut s = format!(
            "SUMMARY {} frames, {:.0} s, mean {:.0} fps; half of the frames under {:.1} ms, 99% under {:.1}, 99.9% under {:.1}",
            self.frames,
            self.ms / 1000.0,
            self.frames as f64 * 1000.0 / self.ms.max(1.0),
            self.under(0.5),
            self.under(0.99),
            self.under(0.999)
        );
        let mut causes: Vec<_> = self.causes.iter().collect();
        causes.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
        for (cause, (n, ms)) in causes {
            let _ = write!(s, "\n  {n} hitches mostly of {cause}: {ms:.0} ms together");
        }
        for (_, line) in &self.worst {
            let _ = write!(s, "\n  one of the worst: {line}");
        }
        Some(s)
    }
}

enum Out {
    Line(String),
    /// fps-*.csv: without the machine's columns, which the writer adds
    Row(String),
}

/// What the writer watches for a freeze.
#[derive(Default)]
struct Beat {
    /// the end of the last frame; `None`: none to wait for (before the first, or the window is not in use)
    last: Option<Instant>,
    at: (f32, f32),
}

pub struct Hitches {
    out: Option<Sender<Out>>,
    writer: Option<JoinHandle<()>>,
    beat: Arc<Mutex<Beat>>,
    start: Instant,
    last: Option<Instant>,
    waited: f64,
    unfocused: bool,
    recent: VecDeque<f64>,
    second: Second,
    run: Run,
    paints: u64,
    hitches: u32,
    panel: bool,
    ui: Option<UiRenderer>,
    lines: [String; 6],
}

impl Hitches {
    /// `scene`: `world` or `menu`.
    pub fn new(cache_dir: Option<&str>, scene: &'static str) -> Self {
        perf::enable();
        let dir = PathBuf::from(cache_dir.unwrap_or("target")).join("Logs");
        let beat = Arc::<Mutex<Beat>>::default();
        let (out, lines) = channel();
        let start = Instant::now();
        let watched = beat.clone();
        let writer = std::thread::Builder::new()
            .name("stutter log".into())
            .spawn(move || Writer::new(dir, scene, start).run(&lines, &watched))
            .map_err(|e| log::error!("the stutter log: {e}"));
        Self {
            out: Some(out),
            writer: writer.ok(),
            beat,
            start,
            last: None,
            waited: 0.0,
            unfocused: false,
            recent: VecDeque::with_capacity(RECENT + 1),
            second: Second::default(),
            run: Run::default(),
            paints: 0,
            hitches: 0,
            panel: false,
            ui: None,
            lines: Default::default(),
        }
    }

    /// A frame is due from now on, though none was drawn yet.
    pub fn waiting(self) -> Self {
        self.beat(Some(self.start), (0.0, 0.0));
        self
    }

    /// Shows or hides the panel; `true` when it shows.
    pub fn toggle_panel(&mut self) -> bool {
        self.panel = !self.panel;
        self.panel
    }

    /// Something else for hitches.txt.
    pub fn tell(&self, what: String) {
        if let Some(out) = &self.out {
            let _ = out.send(Out::Line(what));
        }
    }

    /// The system may stop drawing a window that is not in use: no freeze then.
    pub fn focus(&mut self, gained: bool) {
        self.unfocused = !gained;
        self.beat(None, (0.0, 0.0));
    }

    /// The frame limit slept this long after the last recorded frame.
    pub fn waited(&mut self, ms: f64) {
        self.waited += ms;
    }

    fn beat(&self, last: Option<Instant>, at: (f32, f32)) {
        let mut beat = self.beat.lock().unwrap_or_else(PoisonError::into_inner);
        *beat = Beat { last, at };
    }

    /// The end of a frame.
    pub fn frame(&mut self, f: &Frame, scene: Scene) {
        let now = Instant::now();
        let last = self.last.replace(now);
        self.beat((!self.unfocused).then_some(now), (f.x, f.y));
        let waited = std::mem::take(&mut self.waited);
        let times = perf::take();
        let Some(last) = last else {
            self.paints = scene.chunk_paints;
            return;
        };
        let total = (now - last).as_secs_f64() * 1000.0;
        for line in self.judge(f, total, waited, scene, &times) {
            if let Some(out) = &self.out {
                // the writer is gone: its thread did not start, which was told
                let _ = out.send(line);
            }
        }
    }

    /// What a frame gives the files: a hitch, a slow second, a second's row, nothing.
    fn judge(
        &mut self,
        f: &Frame,
        total: f64,
        waited: f64,
        scene: Scene,
        times: &[Timing],
    ) -> Vec<Out> {
        let mut out = Vec::new();
        let painted = scene.chunk_paints.saturating_sub(self.paints);
        self.paints = scene.chunk_paints;
        let parts = parts(f, total, waited);
        let mut sorted: Vec<f64> = self.recent.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let learned = sorted.len() >= LEARN;
        let t = self.start.elapsed().as_secs_f64();
        let at = |what: String| {
            let speed = scene
                .km_hour
                .map_or("on foot".into(), |k| format!("{k:.0} km/h"));
            let back = if self.unfocused {
                ", window not in use"
            } else {
                ""
            };
            let (x, y, zombies) = (f.x, f.y, scene.zombies);
            format!("+{t:.1}s {what} | at {x:.0},{y:.0} {speed}, {zombies} zombies{back}")
        };
        let normal = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        if total >= FREEZE_S[0] * 1000.0 || learned && total >= HITCH_MS.max(normal * HITCH_TIMES) {
            let mut line = format!(
                "{}, {painted} chunks painted, {} map changes\n    parts: {}",
                at(format!("HITCH {total:.0} ms (normal {normal:.1})")),
                f.commits,
                list(parts, 1.0)
            );
            for (what, told) in [
                ("detail", spans(times, 1.0, |t| !t.worker && !is_gpu(t))),
                ("card", spans(times, 0.1, is_gpu)),
                ("other threads, ended", spans(times, 1.0, |t| t.worker)),
                ("still running", running()),
            ] {
                if !told.is_empty() {
                    let _ = write!(line, "\n    {what}: {told}");
                }
            }
            self.hitches += 1;
            self.second.hitches += 1;
            let most = parts.iter().max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((cause, _)) = most {
                let c = self.run.causes.entry(cause).or_default();
                *c = (c.0 + 1, c.1 + total);
            }
            let worst = &mut self.run.worst;
            let first = line.lines().next().unwrap_or_default();
            worst.push((total, format!("{first}: {}", list(parts, total * 0.15))));
            worst.sort_by(|a, b| b.0.total_cmp(&a.0));
            worst.truncate(5);
            self.lines[3] = format!("last hitch {total:.0} ms: {}", list(parts, total * 0.15));
            let detail = spans(times, total * 0.1, |t| !t.worker && !is_gpu(t));
            self.lines[4] = format!("  {detail}");
            out.push(Out::Line(line));
        }
        self.recent.push_back(total);
        if self.recent.len() > RECENT {
            self.recent.pop_front();
        }
        self.run.frame(total);
        let s = &mut self.second;
        s.add(total, &parts, times);
        s.paints += painted;
        s.map_changes += f.commits as u64;
        if s.ms < 1000.0 {
            return out;
        }
        let mut s = std::mem::take(&mut self.second);
        let n = f64::from(s.frames);
        let fps = 1000.0 * n / s.ms;
        for t in &mut s.times {
            t.ms /= n;
        }
        s.times.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        let mean = s.parts.map(|(name, ms)| (name, ms / n));
        let card = spans(&s.times, 0.01, is_gpu);
        // a second that is slow only because of its hitches is told by them
        if fps < SLOW_FPS && s.hitches == 0 && learned {
            out.push(Out::Line(format!(
                "{}\n    mean per frame: {}\n    detail: {}\n    card: {card}",
                at(format!("SLOW {fps:.0} fps (worst {:.0} ms)", s.worst)),
                list(mean, 0.5),
                spans(&s.times, 0.5, |t| !t.worker && !is_gpu(t)),
            )));
        }
        let waiting = perf::all_waiting();
        if !waiting.is_empty() {
            let told: Vec<_> = waiting
                .iter()
                .map(|(what, n)| format!("{what} {n}"))
                .collect();
            out.push(Out::Line(at(format!("WAITING {}", told.join(", ")))));
        }
        let gpu: f64 = s.times.iter().filter(|t| is_gpu(t)).map(|t| t.ms).sum();
        let mut row = format!(
            "{t:.1},{:.1},{:.1},{fps:.1},{:.2},{:.1},{},{:.0},{},{},{},{gpu:.2}",
            f.x,
            f.y,
            s.ms / n,
            s.worst,
            s.hitches,
            scene.km_hour.unwrap_or(0.0),
            scene.zombies,
            s.paints,
            s.map_changes
        );
        for (_, ms) in mean {
            let _ = write!(row, ",{ms:.2}");
        }
        out.push(Out::Row(row));
        self.lines[0] = format!(
            "{fps:.0} fps   {:.1} ms   worst {:.0} ms",
            s.ms / n,
            s.worst
        );
        self.lines[1] = list(mean, 0.5);
        self.lines[2] = card;
        self.lines[5] = format!("{} hitches   F8 closes", self.hitches);
        out
    }

    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) {
        if !self.panel {
            return;
        }
        let quads = self.panel_quads(size).quads;
        let ui = self
            .ui
            .get_or_insert_with(|| UiRenderer::new(device, format));
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stutter panel"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            ui.draw_quads(device, queue, &mut pass, size, &quads);
        }
        queue.submit([enc.finish()]);
    }

    /// Bottom left: a bar per frame (full height: 100 ms) over the lines.
    fn panel_quads(&self, size: (u32, u32)) -> HudDrawList {
        let mut d = HudDrawList::default();
        let (w, h) = (740.0, 226.0);
        let (x, y) = (12.0, size.1 as f32 - h - 12.0);
        d.push_rect(x, y, w, h, [0.0, 0.0, 0.0, 0.75], 4.0);
        for (i, ms) in self.recent.iter().enumerate() {
            let tall = (*ms as f32).min(100.0);
            let color = match *ms {
                ms if ms >= HITCH_MS => [1.0, 0.25, 0.2, 1.0],
                ms if ms >= 1000.0 / 60.0 => [1.0, 0.8, 0.2, 1.0],
                _ => [0.3, 0.9, 0.4, 1.0],
            };
            d.push_rect(
                x + 10.0 + i as f32 * 3.0,
                y + 106.0 - tall,
                2.0,
                tall,
                color,
                0.0,
            );
        }
        for (i, line) in self.lines.iter().enumerate() {
            let line: String = line.chars().take(118).collect();
            d.push_text(x + 10.0, y + 114.0 + i as f32 * 18.0, &line, 1.0, [1.0; 4]);
        }
        d
    }
}

impl Drop for Hitches {
    fn drop(&mut self) {
        self.beat(None, (0.0, 0.0));
        if let (Some(out), Some(summary)) = (&self.out, self.run.summary()) {
            let _ = out.send(Out::Line(summary));
        }
        // the writer ends with the channel
        self.out = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

/// The thread that writes the files, so that the disk never holds a frame, and sees the frames that do not end.
struct Writer {
    dir: PathBuf,
    scene: &'static str,
    start: Instant,
    lines: Option<File>,
    rows: Option<File>,
    machine: Machine,
}

fn opened(path: &Path, fresh: bool) -> Option<File> {
    let open = || {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let big = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
        let mut o = OpenOptions::new();
        if fresh || big {
            o.write(true).truncate(true);
        } else {
            o.append(true);
        }
        o.create(true).open(path)
    };
    open()
        .map_err(|e: std::io::Error| log::error!("{}: {e}", path.display()))
        .ok()
}

/// One write, so a line of the menu's writer and one of the world's never mix. A failed one closes the file.
fn write(file: &mut Option<File>, line: &str) {
    if let Some(f) = file {
        if let Err(e) = f.write_all(format!("{line}\n").as_bytes()) {
            log::error!("the stutter log: {e}");
            *file = None;
        }
    }
}

impl Writer {
    fn new(dir: PathBuf, scene: &'static str, start: Instant) -> Self {
        Self {
            dir,
            scene,
            start,
            lines: None,
            rows: None,
            machine: Machine::new(),
        }
    }

    /// The files are made at the first frame's news: a scene that never drew leaves the last run's.
    fn open(&mut self) {
        if self.lines.is_some() || self.rows.is_some() {
            return;
        }
        self.lines = opened(&self.dir.join("hitches.txt"), false);
        let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let head = format!(
            "== {} {now}, times in ms; {}",
            self.scene,
            self.machine.about()
        );
        write(&mut self.lines, &head);
        self.rows = opened(&self.dir.join(format!("fps-{}.csv", self.scene)), true);
        let mut head = String::from(
            "time_s,x,y,fps,mean_ms,worst_ms,hitches,km_hour,zombies,chunks_painted,map_changes,card_ms",
        );
        for (name, _) in parts(&Frame::default(), 0.0, 0.0) {
            let _ = write!(head, ",{}", name.replace(' ', "_"));
        }
        head.push_str(Machine::COLUMNS);
        write(&mut self.rows, &head);
    }

    fn run(&mut self, news: &Receiver<Out>, beat: &Mutex<Beat>) {
        let mut told = 0;
        loop {
            match news.recv_timeout(Duration::from_millis(250)) {
                Ok(Out::Line(line)) => {
                    self.open();
                    write(&mut self.lines, &line);
                }
                Ok(Out::Row(row)) => {
                    self.open();
                    let row = row + &self.machine.row();
                    write(&mut self.rows, &row);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let (last, at) = {
                let b = beat.lock().unwrap_or_else(PoisonError::into_inner);
                (b.last, b.at)
            };
            let frozen = last.map_or(0.0, |l| l.elapsed().as_secs_f64());
            if frozen < FREEZE_S[0] {
                told = 0;
            } else if FREEZE_S.get(told).is_some_and(|s| frozen >= *s) {
                told += 1;
                self.open();
                let line = format!(
                    "+{:.1}s FREEZE no frame for {frozen:.0} s, at {:.0},{:.0} | running: {}",
                    self.start.elapsed().as_secs_f64(),
                    at.0,
                    at.1,
                    running()
                );
                write(&mut self.lines, &line);
            }
        }
    }
}

/// What the game and the whole computer use.
struct Machine {
    system: sysinfo::System,
    pid: Option<sysinfo::Pid>,
}

impl Machine {
    const COLUMNS: &'static str =
        ",game_memory_mb,free_memory_mb,game_cpu_percent,computer_cpu_percent,disk_read_mb,disk_written_mb";

    fn new() -> Self {
        let mut system = sysinfo::System::new();
        system.refresh_memory();
        system.refresh_cpu_usage();
        Self {
            system,
            pid: sysinfo::get_current_pid().ok(),
        }
    }

    fn about(&self) -> String {
        let cpus = self.system.cpus();
        format!(
            "{}, {} threads, {} MB, {} {}",
            cpus.first().map_or("?", |c| c.brand().trim()),
            cpus.len(),
            self.system.total_memory() >> 20,
            sysinfo::System::name().unwrap_or_default(),
            sysinfo::System::os_version().unwrap_or_default()
        )
    }

    /// Since the row before: the game's share is of one processor thread, the computer's of all of them.
    fn row(&mut self) -> String {
        let s = &mut self.system;
        s.refresh_memory();
        s.refresh_cpu_usage();
        let kind = sysinfo::ProcessRefreshKind::new()
            .with_cpu()
            .with_memory()
            .with_disk_usage();
        if let Some(pid) = self.pid {
            s.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[pid]), kind);
        }
        let mb = |bytes: u64| bytes >> 20;
        let game = self.pid.and_then(|pid| s.process(pid));
        let disk = game.map(|p| p.disk_usage()).unwrap_or_default();
        format!(
            ",{},{},{:.0},{:.0},{:.1},{:.1}",
            game.map_or(0, |p| mb(p.memory())),
            mb(s.available_memory()),
            game.map_or(0.0, |p| p.cpu_usage()),
            s.global_cpu_usage(),
            disk.read_bytes as f64 / 1e6,
            disk.written_bytes as f64 / 1e6
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(h: &mut Hitches, f: &Frame, total: f64, n: usize) -> Vec<String> {
        let one = |_| h.judge(f, total, 0.0, Scene::default(), &[]);
        let told = (0..n).flat_map(one);
        told.filter_map(|o| match o {
            Out::Line(l) => Some(l),
            Out::Row(_) => None,
        })
        .collect()
    }

    #[test]
    fn a_long_frame_is_told_with_its_cause_and_steady_ones_are_not() {
        let mut h = Hitches::new(None, "world");
        let quick = Frame {
            cpu: 5.0,
            draw: 5.0,
            ..Default::default()
        };
        assert!(run(&mut h, &quick, 6.0, 300).is_empty());
        let long = Frame {
            cpu: 118.0,
            draw: 12.0,
            stream: 100.0,
            commits: 2,
            ..Default::default()
        };
        let told = run(&mut h, &long, 120.0, 1);
        assert_eq!(told.len(), 1);
        let line = &told[0];
        assert!(line.contains("HITCH 120 ms (normal 6.0)"), "{line}");
        let parts = "2 map changes\n    parts: map streaming 100.0, draw 12.0, frame other 6.0, outside the frame 2.0";
        assert!(line.contains(parts), "{line}");
        assert!(run(&mut h, &quick, 6.0, 300).is_empty());
        let summary = h.run.summary().unwrap_or_default();
        assert!(summary.starts_with("SUMMARY 601 frames"), "{summary}");
        assert!(
            summary.contains("1 hitches mostly of map streaming: 120 ms"),
            "{summary}"
        );
    }

    #[test]
    fn a_low_rate_without_hitches_is_told_once_a_second() {
        let mut h = Hitches::new(None, "world");
        let slow = Frame {
            cpu: 40.0,
            draw: 40.0,
            ..Default::default()
        };
        // 25 fps: the first 60 frames only teach what is normal
        let told = run(&mut h, &slow, 40.0, 125);
        assert_eq!(told.len(), 3);
        assert!(told[0].contains("SLOW 25 fps (worst 40 ms)"), "{}", told[0]);
        assert!(told[0].contains("mean per frame: draw 40.0"), "{}", told[0]);
    }

    #[test]
    fn a_frame_that_does_not_end_is_told_while_it_lasts() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut h = Hitches::new(dir.path().to_str(), "world");
        h.frame(&Frame::default(), Scene::default());
        let stuck = perf::span("the stuck part");
        std::thread::sleep(Duration::from_millis(1600));
        drop(stuck);
        drop(h);
        let log = std::fs::read_to_string(dir.path().join("Logs/hitches.txt"))?;
        assert_eq!(log.matches("FREEZE no frame for").count(), 1, "{log}");
        assert!(log.contains("the stuck part [w"), "{log}");
        Ok(())
    }
}
