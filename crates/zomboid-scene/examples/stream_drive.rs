//! What the World Streamer's thread keeps up with while a car drives over new ground, without a window:
//! stream_drive <game root> <copy of a save, written to> <x> <y> <dx a second> <dy a second> <seconds> <radius>
use std::time::{Duration, Instant};
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_scene::async_stream::{AsyncWorldStreamer, Completion, NewWorld};

struct Log;
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("zomboid_scene")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    log::set_logger(&Log).expect("the only logger");
    log::set_max_level(log::LevelFilter::Debug);
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize| a[i].parse::<f32>().expect("a number");
    let (x, y, dx, dy, seconds, radius) = (n(3), n(4), n(5), n(6), n(7), n(8) as i32);
    let world = NewWorld {
        sandbox: SandboxOptions::new(),
        clock: GameTime::default(),
        cache_dir: a[2].clone(),
    };
    let mut worker = AsyncWorldStreamer::spawn_new_world(
        a[1].clone().into(),
        a[2].clone().into(),
        (x, y),
        radius,
        true,
        None,
        None,
        None,
        world,
    )
    .expect("worker");
    while !worker.has_completion() {
        std::thread::sleep(Duration::from_millis(5));
    }
    let start = Instant::now();
    let (mut chunks, mut commits, mut print) = (0, 0, 1.0);
    let mut last = start;
    // the route, then until nothing comes for two seconds
    loop {
        let t = start.elapsed().as_secs_f32();
        let d = t.min(seconds);
        worker.request(x + dx * d, y + dy * d).expect("request");
        for c in worker.poll() {
            match c {
                Completion::Prepared(s) => {
                    commits += 1;
                    chunks += s.report.loaded;
                    last = Instant::now();
                }
                Completion::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        if t > print {
            println!("{print:3.0} s: {chunks} chunks in {commits} publications");
            print += 1.0;
        }
        if t > seconds && last.elapsed() > Duration::from_secs(2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let lag = (last - start).as_secs_f32() - seconds;
    println!("{chunks} chunks in {commits} publications, done {lag:.1} s after the car stopped");
}
